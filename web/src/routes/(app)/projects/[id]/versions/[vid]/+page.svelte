<!--
	The review room (redesign W1): the picture, the comments beside it (under it on a phone, in a drawer on
	a phone held sideways) and one bar at the foot of the comments. Clients and the studio use the same room;
	clients see their own numbering ("Version 2"), item names only, never file names or artists.

	- Tap or click the picture to comment; on a laptop a drag is an area. On video a tap while it plays
	  pauses. On a model a tap pins and a drag turns. "General comment" is for the rest. `gestures.ts`
	  holds the pointer language, `AnnotationLayer` the keyboard one.
	- Writes go through the comment store (`invalidate: false`), so the player never reloads. The store
	  hangs on the version, so a live update keeps the selected comment and the place.
	- Deep links `?item=<file>&comment=<id>` open the item, the frame and the comment. `?all=1` (studio)
	  lists the whole project's comments: the old feedback board.
	- What the bar says and which button is the main one: `room-rules.ts`.
-->
<script lang="ts">
	import { onMount, tick, untrack } from 'svelte';
	import { goto, invalidate } from '$app/navigation';
	import { page } from '$app/state';
	import { flagSentences } from '$lib/admin/errors';
	import { api, sendJson } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import { instantDay, istToday, rowDay } from '$lib/format';
	import MediaStage from '$lib/media/MediaStage.svelte';
	import { formatBytes, formatDuration } from '$lib/media/format';
	import type { Marking } from '$lib/media/gestures';
	import { ManifestError, fetchManifest, loadManifest, type ManifestHandle } from '$lib/media/manifest';
	import { VIDEO_SHORTCUTS } from '$lib/media/player';
	import { isStudioManifest, type ItemClient, type ItemStudio, type MediaManifest, type VersionClient, type VersionStudio } from '$lib/media/types';
	import {
		clientFullTitle,
		clientTitle,
		fileStatus,
		studioTitle,
		versionActions,
		type MilestoneKind
	} from '$lib/project/versions';
	import type { ClientContact, StudioMilestone } from '$lib/project/types';
	import AddressesPicker from '$lib/review/AddressesPicker.svelte';
	import AnnotationLayer, { type PlacedMark } from '$lib/review/AnnotationLayer.svelte';
	import ChangeStepper from '$lib/review/ChangeStepper.svelte';
	import CommentPanel from '$lib/review/CommentPanel.svelte';
	import CompareToggle, { compareFrame } from '$lib/review/CompareToggle.svelte';
	import Composer from '$lib/review/Composer.svelte';
	import ComposerSheet from '$lib/review/ComposerSheet.svelte';
	import ItemStrip from '$lib/review/ItemStrip.svelte';
	import MarkerLayer from '$lib/review/MarkerLayer.svelte';
	import RequestCard from '$lib/review/RequestCard.svelte';
	import QcBar from '$lib/review/QcBar.svelte';
	import { checkingNow } from '$lib/review/qc-rules';
	import ReviewActions from '$lib/review/ReviewActions.svelte';
	import RoundsDialog from '$lib/review/RoundsDialog.svelte';
	import { type ContentBox } from '$lib/review/anchors';
	import { isStudioPanel, type ListedComment, type RoundPanel } from '$lib/review/dialogs';
	import { keepDraft, keepOpened, keepRoom, openedItems, readDraft, readOpened, readRoom, type RoomMemory } from '$lib/review/draft-store';
	import type { LookSetting, PinData, PinMarker } from '$lib/review/pins';
	import { changesOf, commentHint, declinedOf, roundCost, shownNumbers, studioStateLine, whereText, type Change, type NotMade } from '$lib/review/room-rules';
	import { createCommentStore } from '$lib/review/store.svelte';
	import { setStudioContext } from '$lib/review/studio-context';
	import { authorName, isStudioComment, isUnsent, type AnchorBody, type Comment } from '$lib/review/types';
	import { shouldRefresh } from '$lib/review/review-rules';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { DOWNLOAD, PLUS } from '$lib/ui/icons';
	import { contactMailto, firstName } from '$lib/project/contact';
	import { downloadFile } from '$lib/project/download';
	import OverflowMenu from '$lib/ui/OverflowMenu.svelte';
	import Popover from '$lib/ui/Popover.svelte';
	import { messageOf, provideMutator } from '$lib/ui/mutate.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import type { MenuEntry } from '$lib/ui/types';

	type Board = components['schemas']['FeedbackBoard'];

	let { data } = $props();
	const mutator = provideMutator();

	const studio = $derived(data.side === 'studio');
	// By name only: `data` is new after every reload, and the player must not start again for that.
	const projectId = $derived(data.id);
	const items = $derived<(ItemStudio | ItemClient)[]>(data.version.items);
	const sv = $derived(data.side === 'studio' ? (data.version as VersionStudio) : null);
	// The version names its milestone itself for clients (D9, P-6): never the plan's own copy.
	const milestoneName = $derived(data.side === 'client' ? (data.version as VersionClient).milestone_name : (data.milestone?.name ?? ''));
	const clientNumber = $derived((data.version as { client_number?: number | null }).client_number ?? null);
	/** "Version 2"; a version never shared is "Draft 3". */
	const label = $derived(clientNumber ? `Version ${clientNumber}` : `Draft ${sv?.number ?? ''}`);
	const title = $derived(
		data.side === 'studio' ? `${milestoneName}, ${label}` : clientFullTitle(data.version as VersionClient, milestoneName)
	);
	const base = $derived(`/projects/${data.id}/versions`);

	// ---- The item on stage ------------------------------------------------------------------

	let current = $state<string | undefined>(undefined);
	$effect.pre(() => {
		const wanted = page.url.searchParams.get('item');
		const ids = items.map((i) => i.file.id);
		if (current && ids.includes(current)) return;
		current = wanted && ids.includes(wanted) ? wanted : ids[0];
	});
	const index = $derived(Math.max(0, items.findIndex((i) => i.file.id === current)));
	const shown = $derived(items[index] ?? null);

	function select(id: string) {
		if (id === current) return;
		current = id;
		comparing = false;
		const url = new URL(page.url.href);
		url.searchParams.set('item', id);
		// A shallow, replacing navigation: the address changes, nothing reloads (QA3-16).
		goto(url, { shallow: true, replace: true, state: {} }).catch(() => {
			// Before the router is ready: the item just isn't in the address.
		});
	}

	// Before: the same item's file in the version before this one, at the same frame and zoom.
	let comparing = $state(false);
	const compareWith = $derived.by(() => {
		if (!shown) return null;
		const vs = data.siblings as (VersionStudio | VersionClient)[];
		const num = (v: VersionStudio | VersionClient) =>
			data.side === 'client' ? (v as VersionClient).client_number : (v as VersionStudio).number;
		const mine = num(data.version as VersionStudio | VersionClient);
		for (const v of vs.filter((x) => num(x) < mine).sort((a, b) => num(b) - num(a))) {
			const it = (v.items as (ItemStudio | ItemClient)[]).find((i) => i.slot_id === shown.slot_id);
			if (!it) continue;
			const n = (v as { client_number?: number | null }).client_number;
			return {
				label: data.side === 'client' ? clientTitle(v as VersionClient) : n ? `Version ${n}` : studioTitle(v as VersionStudio).replace(/^V/, 'Draft '),
				fileId: it.file.id,
				frames: it.file.frame_count ?? null
			};
		}
		return null;
	});
	const stageFile = $derived(comparing && compareWith ? compareWith.fileId : current);
	let compareNote = $state<string | null>(null);
	/** The still's zoom per item, so Before shows the same spot. */
	const kept: Record<string, { zoom: number; cx: number; cy: number }> = {};
	const keptFor = (slot: string) => (kept[slot] ??= { zoom: 1, cx: 0.5, cy: 0.5 });

	// Thumbnails are fetched when the strip shows them (100 items: not 100 requests).
	let thumbs = $state<Record<string, string | null>>({});
	const asked = new Set<string>();
	function needThumbs(ids: string[]) {
		for (const id of ids) {
			const item = items.find((i) => i.file.id === id);
			if (!item || asked.has(id) || ('status' in item.file && item.file.status !== 'ready')) continue;
			asked.add(id);
			fetchManifest(fetch, data.id, id)
				.then((m) => {
					thumbs[id] = m.sources.find((s) => s.rendition === 'image_thumb')?.url ?? m.poster?.url ?? null;
				})
				.catch(() => asked.delete(id));
		}
	}

	// The shown file's signed manifest, refreshed before its URLs expire.
	let manifest = $state<MediaManifest | null>(null);
	let problem = $state('');
	let again = $state(0);
	let frame = $state(0);
	let handle: ManifestHandle | null = null;

	$effect(() => {
		const project = projectId;
		const file = stageFile;
		void again;
		if (!file) return;
		let cancelled = false;
		problem = '';
		const keep = untrack(() => (frameBefore.slot === shown?.slot_id ? frame : 0));
		frameBefore = { slot: untrack(() => shown?.slot_id ?? '') };
		frame = 0;
		compareNote = null;
		const have = recent(file);
		if (have) manifest = have;
		if (keep > 0) {
			const frames = untrack(() => (comparing ? compareWith?.frames : shown?.file.frame_count));
			const k = compareFrame(keep, frames);
			pendingSeek ??= k.frame;
			compareNote = k.note;
		}
		void loadManifest(fetch, project, file, { onChange: (m) => (manifest = m) })
			.then((h) => {
				if (cancelled) return h.dispose();
				handle = h;
				manifest = h.current;
			})
			.catch((e) => {
				if (cancelled) return;
				manifest = null;
				problem =
					e instanceof ManifestError && e.status === 404
						? 'This file is no longer available. Reload the page to see the version as it is now.'
						: 'The picture could not be loaded. Check your connection and try again.';
			});
		return () => {
			cancelled = true;
			handle?.dispose();
			handle = null;
		};
	});
	let frameBefore = { slot: '' };

	// Before answers at once: its manifest and its picture are fetched as soon as there is one.
	const known = new Map<string, { m: MediaManifest; at: number }>();
	const recent = (id: string) => {
		const k = known.get(id);
		return k && Date.now() - k.at < 5 * 60_000 ? k.m : null;
	};
	$effect(() => {
		if (manifest) known.set(manifest.file_id, { m: manifest, at: Date.now() });
	});
	$effect(() => {
		const id = compareWith?.fileId;
		const project = projectId;
		if (!id || untrack(() => recent(id))) return;
		const t = setTimeout(() => {
			fetchManifest(fetch, project, id)
				.then((m) => {
					known.set(id, { m, at: Date.now() });
					const still = m.sources.find((s) => s.rendition === 'image_review');
					if (!still) return;
					const pre = new Image();
					pre.crossOrigin = 'anonymous';
					pre.src = still.url;
				})
				.catch(() => {});
		}, 800);
		return () => clearTimeout(t);
	});

	// A file still being prepared appears by itself.
	const preparing = $derived(!!manifest && isStudioManifest(manifest) && (manifest.status === 'processing' || manifest.status === 'uploaded' || manifest.status === 'uploading'));
	$effect(() => {
		if (!preparing) return;
		const t = setInterval(() => void handle?.refresh().catch(() => {}), 10_000);
		return () => clearInterval(t);
	});

	// ---- Comments ---------------------------------------------------------------------------

	// One store per version. `data` is new after every reload (a live update asks for one), so the
	// store hangs on the version's name only: a new one would drop the selected comment (STUDIO-11).
	const storeFor = $derived(`${data.id} ${data.version.id} ${data.side}`);
	const store = $derived.by(() => {
		void storeFor;
		return untrack(() =>
			createCommentStore({ project: data.id, version: data.version.id, side: data.side, fetch, initial: data.comments })
		);
	});
	$effect(() => store.start());
	const rows = $derived(store.comments as Comment[]);

	// The whole project's comments (the old feedback board).
	let board = $state<Board | null>(null);
	let boardRead = 0;
	$effect.pre(() => {
		const fresh = data.side === 'studio' ? data.board : null;
		untrack(() => (board = fresh));
		boardRead = Date.now();
	});
	async function refreshBoard() {
		if (!board) return;
		const res = await api(fetch, `/api/projects/${encodeURIComponent(data.id)}/feedback`).catch(() => null);
		if (res?.ok) board = (await res.json()) as Board;
		boardRead = Date.now();
	}
	$effect(() => {
		// The store's list moved (live, focus, a write): the project's list is read again with it.
		void store.lastUpdated;
		untrack(() => {
			if (board && shouldRefresh(boardRead, Date.now(), 1500)) void refreshBoard();
		});
	});

	let requests = $state<{ id: string; label: string; round_id?: string | null }[]>([]);
	const waitingRounds = $derived(
		new Set([
			...requests.map((r) => r.round_id).filter((x): x is string => !!x),
			...(board?.rounds.filter((r) => r.extra_status === 'pending').map((r) => r.id) ?? [])
		])
	);
	const can = $derived(new Set(data.can));
	const writable = $derived(data.side === 'studio' && !data.previewing);
	const me = $derived(data.side === 'studio' ? (data.me.user_id as string) : '');
	function refreshed() {
		void store.refresh();
		void refreshBoard();
	}
	setStudioContext({
		get projectId() {
			return data.id;
		},
		get me() {
			return me;
		},
		get mayAssign() {
			return writable && can.has('comment.assign');
		},
		get mayResolveAny() {
			return writable && can.has('comment.resolve_any');
		},
		get mayResolveOwn() {
			return writable && can.has('comment.resolve_own');
		},
		get canSeeNames() {
			return can.has('people.view_artist_names');
		},
		get waitingRounds() {
			return waitingRounds;
		},
		changed: refreshed
	});

	let panel = $state<RoundPanel | null>(null);
	let contact = $state<ClientContact | null>(null);
	// A file with no preview (UI audit 24 Dec, no. 28): the stage takes only the room its sentence
	// needs on a phone, and offers the file: a logged download to whoever may download review files
	// (`files.view_internal`; a client never may, D20), else a message to the studio's contact.
	const noPreviewHere = $derived(!!manifest && manifest.file_id === stageFile && manifest.sources.length === 0);
	const mayDownload = $derived(data.side === 'studio' && !data.previewing && can.has('files.view_internal'));
	const askFile = $derived(!studio && contact ? contactMailto(contact, `${data.project.name}: the file for ${shown?.slot_name ?? 'this item'}`) : null);
	let fileProblem = $state('');
	async function downloadShown() {
		if (!manifest || mutator.busy) return;
		fileProblem = await downloadFile(mutator, data.id, manifest.file_id);
	}
	/** The client's answer day: at the top of the comments on a phone (UX review 11.7). */
	let dueText = $state('');
	const clientPanel = $derived(panel && !isStudioPanel(panel) ? panel : null);
	let actions: ReviewActions | undefined = $state();

	// What this person opened, looked at and ticked on this version (kept for the tab, per person).
	// svelte-ignore state_referenced_locally
	let memory = $state<RoomMemory>({ opened: [], looked: [], fine: [], wanted: {}, approve: [] });
	let remembered = $state(false);
	const memoryKey = $derived(data.version.id);
	$effect.pre(() => {
		const key = memoryKey;
		if (typeof sessionStorage === 'undefined') return;
		untrack(() => {
			memory = readRoom(data.viewer, key);
			memory.opened = [...new Set([...memory.opened, ...readOpened(data.viewer, key)])];
			remembered = true;
		});
	});
	$effect(() => {
		if (!remembered) return;
		keepRoom(data.viewer, memoryKey, $state.snapshot(memory));
		keepOpened(data.viewer, memoryKey, $state.snapshot(memory.opened));
	});
	$effect(() => {
		const id = shown?.id;
		if (id && manifest?.file_id === current) untrack(() => !memory.opened.includes(id) && memory.opened.push(id));
	});
	const openedHere = $derived(openedItems(memory.opened, rows));
	const unopened = $derived(items.filter((i) => !openedHere.has(i.id)).map((i) => i.slot_name));

	// The words of the changes the studio has not made live on the version they were asked on, and so do the
	// declined ones and the numbers given so far: the earlier versions' comments are read once, and again
	// when what is still open changes.
	let earlierRows = $state<Comment[]>([]);
	const earlier = $derived(
		studio || !clientPanel?.is_current || clientPanel.approved
			? []
			: (data.siblings as VersionClient[])
					.filter((v) => v.client_number < (clientNumber ?? 0))
					.sort((a, b) => b.client_number - a.client_number)
	);
	const earlierKey = $derived(earlier.map((v) => v.id).join());
	const carried = $derived(clientPanel?.carried_open_comments ?? []);
	const carriedKey = $derived(carried.map((c) => c.comment_id).join());
	$effect(() => {
		void carriedKey;
		void earlierKey;
		const versions = untrack(() => [...new Set([...earlier.map((v) => v.id), ...carried.map((c) => c.version_id)])]);
		if (versions.length === 0) return void (earlierRows = []);
		let cancelled = false;
		void Promise.all(
			versions.map((v) =>
				api(fetch, `/api/projects/${encodeURIComponent(data.id)}/versions/${encodeURIComponent(v)}/comments`)
					.then(async (r) => (r.ok ? ((await r.json()) as { comments: Comment[] }).comments : []))
					.catch(() => [])
			)
		).then((all) => {
			// A change an earlier version made is listed there and where it was asked.
			if (!cancelled) earlierRows = [...new Map(all.flat().map((c) => [c.id, c])).values()];
		});
		return () => {
			cancelled = true;
		};
	});
	const notMade = $derived<NotMade[]>([
		...carried.map((c) => {
			const row = earlierRows.find((r) => r.id === c.comment_id);
			return { comment_id: c.comment_id, number: c.number, body: row?.body ?? `Comment ${c.number ?? ''}`, item: row?.slot_name ?? `Version ${c.version_client_number ?? ''}` };
		}),
		...declinedOf(earlierRows, earlier[0]?.shared_at, earlier[0]?.id)
	]);
	const changes = $derived<Change[]>(
		// Only on the version that is with the client now: on an earlier one they are its own sent comments.
		studio || !clientPanel?.is_current || clientPanel.approved
			? []
			: changesOf(
					rows.map((c) => (isUnsent(c) && memory.wanted[c.id] ? { ...c, reopens: memory.wanted[c.id] } : c)),
					notMade,
					new Set(memory.looked),
					new Set(memory.fine)
				)
	);
	const numbers = $derived(
		shownNumbers(
			board ? (board.comments as Comment[]) : rows,
			[...carried, ...earlierRows].map((c) => c.number ?? 0),
			new Set(store.disputes.map((d) => d.comment_id))
		)
	);
	const mayAnswer = $derived(!!clientPanel && clientPanel.is_current && !clientPanel.approved && !clientPanel.archived && store.composer.allowed);
	const disagreed = $derived(new Set(store.disputes.filter((d) => d.mine).map((d) => d.comment_id)));
	const listedComments = $derived<ListedComment[]>(
		rows.map((c) => ({
			id: c.id,
			label: `${numbers.get(c.id) ?? 'Note'} · ${authorName(c)}: ${c.body || 'no text'}`,
			body: c.body || 'Not yet (no text)',
			item: whereText(c, items.find((i) => i.id === c.item_id)?.file.fps)
		}))
	);
	const listedItems = $derived(items.map((i) => ({ id: i.id, name: i.slot_name })));

	// ---- Approve this one (S1) --------------------------------------------------------------

	const withStudio = $derived(
		!studio && rows.some((c) => !isStudioComment(c) && c.version_id === data.version.id && !isUnsent(c) && !c.not_sent)
	);
	const approvedItem = $derived(!!shown && !!panel?.approved_items?.includes(shown.id));
	const unsentOn = (item: string) => rows.some((c) => isUnsent(c) && c.item_id === item);
	const mayTick = $derived(
		items.length > 1 && !!clientPanel?.powers.approve && !!clientPanel.powers.send && mayAnswer && !clientPanel.extra_pending && !approvedItem && !withStudio
	);
	const tickedItems = $derived(
		mayTick || clientPanel?.powers.approve
			? items
					.filter((i) => memory.approve.includes(i.id) && !panel?.approved_items?.includes(i.id) && !unsentOn(i.id))
					.map((i) => ({ id: i.id, name: i.slot_name }))
			: []
	);
	function tickItem(on: boolean) {
		const id = shown?.id;
		if (id) memory.approve = on ? [...memory.approve, id] : memory.approve.filter((x) => x !== id);
	}

	// ---- Writing ------------------------------------------------------------------------------

	let stageRef: MediaStage | undefined = $state();
	let layer: AnnotationLayer | undefined = $state();
	let exact = $state(false);
	/** Studio: the words are the client's (D38). */
	let logMode = $state(false);
	interface Pending {
		anchor: AnchorBody;
		at: { x: number; y: number } | HTMLElement;
		/** "Not yet", or "the client says not yet", about this change. */
		about?: { id: string; item: string; log: boolean; made: boolean };
	}
	let pending = $state<Pending | null>(null);
	let composing = $state(false);
	let composeRange = $state<[number, number] | null>(null);
	let composeError = $state('');
	/** The box opened with words typed before, not with words of this moment. */
	let restored = $state(false);
	let area = $state(false);
	let pendingSeek = $state<number | null>(null);
	let stepper: ChangeStepper | undefined = $state();
	/** QA-1, CLIENT-6: text typed in a hidden box, or before a sign-in, comes back. Per person and version. */
	let draftText = $state('');
	// svelte-ignore state_referenced_locally
	let draftVersion = data.version.id;
	let draftKept = $state(false);
	$effect.pre(() => {
		const v = data.version.id;
		if (typeof sessionStorage === 'undefined') return;
		untrack(() => {
			draftVersion = v;
			draftText = readDraft(data.viewer, v);
			draftKept = true;
		});
	});
	$effect(() => {
		const text = draftText;
		if (draftKept) untrack(() => keepDraft(data.viewer, draftVersion, text));
	});

	let phone = $state(false);
	let coarse = $state(false);
	onMount(() => {
		const narrow = matchMedia('(max-width: 767px), (max-height: 479px)');
		const touch = matchMedia('(pointer: coarse)');
		const read = () => {
			phone = narrow.matches;
			coarse = touch.matches;
		};
		read();
		narrow.addEventListener('change', read);
		touch.addEventListener('change', read);
		return () => {
			narrow.removeEventListener('change', read);
			touch.removeEventListener('change', read);
		};
	});

	const kind = $derived(shown?.file.media_kind ?? null);
	const markable = $derived(kind === 'video' || kind === 'image');
	const writeAs = $derived<'draft' | 'studio' | 'log'>(data.side === 'client' ? 'draft' : logMode ? 'log' : 'studio');
	const mayWrite = $derived(store.composer.allowed || (store.mayLog && store.log.allowed));
	$effect(() => {
		// Only the way that is open: logging can be possible where notes are not, and the other way round.
		if (data.side === 'studio' && !store.composer.allowed && store.mayLog && store.log.allowed) logMode = true;
		else if (logMode && !(store.mayLog && store.log.allowed)) logMode = false;
	});
	const canMark = $derived(mayWrite && !comparing && !pending?.about);
	/** The comments of the shown item; a change of an earlier version is shown on the slot it has here. */
	const shownComments = $derived(
		shown ? rows.filter((c) => c.item_id === shown.id || (c.version_id !== data.version.id && c.slot_name === shown.slot_name)) : []
	);
	const selectedComment = $derived(rows.find((c) => c.id === store.selected) ?? null);
	const ticks = $derived(shownComments.map((c) => c.anchor.frame).filter((f): f is number => f != null));
	const shownRange = $derived<[number, number] | null>(
		composing && composeRange
			? composeRange
			: selectedComment?.anchor.range && shownComments.some((c) => c.id === selectedComment.id)
				? [selectedComment.anchor.range[0], selectedComment.anchor.range[1]]
				: null
	);
	const panelItems = $derived(items.map((i) => ({ id: i.id, name: i.slot_name, fps: i.file.fps ?? null })));

	const marking: Marking = {
		get mode() {
			return canMark && markable ? (area ? 'area' : 'point') : 'off';
		},
		tap: (p) => layer?.tap(p),
		rect: (a, b, done) => layer?.rect(a, b, done),
		cancel: () => layer?.cancel()
	};

	async function startCompose(next: Pending) {
		const fresh = !composing;
		composeError = '';
		if (fresh) {
			composeRange = null;
			restored = !next.about && draftText !== '';
		}
		area = false;
		pending = next;
		composing = true;
		await tick();
		// Another spot for the same words: the box moves, the text and the focus stay.
		if (!fresh) document.getElementById('composer-body')?.focus();
	}

	async function onplace(m: PlacedMark) {
		const anchor: AnchorBody = { ...m, frame: kind === 'video' ? frame : null };
		// The box cannot be drawn over a full-screen picture: back to the room, the mark stays.
		if (document.fullscreenElement || document.querySelector('.stage.pseudo')) {
			await stageRef?.leaveFullscreen();
			await new Promise((r) => setTimeout(r, 150));
		}
		await startCompose({ anchor, at: layer?.at(m) ?? { x: 24, y: 120 } });
	}
	function commentWhole(at?: HTMLElement | null) {
		drawer = false;
		const el = at ?? document.querySelector<HTMLElement>('[data-testid="comment-whole"]');
		void startCompose({ anchor: { kind: 'whole', frame: kind === 'video' ? frame : null }, at: el ?? { x: 24, y: 120 } });
	}
	/** "Client said…", Changes: their words, on the picture or for the whole item. */
	function writeForClient() {
		logMode = true;
		void menuGone().then(() => commentWhole());
	}

	/** A menu or dialog that opened this gives the focus back as it closes, which would close the comment box. */
	async function menuGone() {
		for (let i = 0; i < 30 && document.querySelector('.ui-menu, .ui-dialog'); i++) await new Promise((r) => setTimeout(r, 20));
		await new Promise((r) => setTimeout(r, 60));
	}

	const anchorOf = (c: Comment): AnchorBody => {
		const a = c.anchor;
		return { kind: a.kind, x: a.x, y: a.y, w: a.w, h: a.h, frame: a.frame, range: a.range, pin: a.pin };
	};

	/** "Not yet" on a change (D16, M10), "Still want it", or a client's "not yet" the studio writes down. */
	async function notYet(id: string, log = false) {
		const old = [...rows, ...earlierRows].find((c) => c.id === id);
		const item = old && (items.find((i) => i.slot_name === old.slot_name) ?? items[0]);
		if (!old || !item) return void toast('That item is not part of this version.', 'error');
		if (log) await menuGone();
		const from = document.activeElement instanceof HTMLElement ? document.activeElement : null;
		store.select(id);
		openComment(old);
		const made = rows.some((c) => c.id === id);
		// A frame past the end of a shorter new film would be refused: the last one then.
		const anchor = anchorOf(old);
		const last = (item.file.frame_count ?? 0) - 1;
		if (anchor.frame != null && last >= 0 && anchor.frame > last) anchor.frame = last;
		if (anchor.range && last >= 0) anchor.range = [Math.min(anchor.range[0], last), Math.min(anchor.range[1], last)];
		if (item.file.media_kind === 'video' && anchor.frame == null) anchor.frame = 0;
		await tick();
		await startCompose({ anchor, at: from?.isConnected ? from : { x: 200, y: 200 }, about: { id, item: item.id, log, made } });
	}
	/** Studio: an internal note at the same spot. */
	async function noteAt(id: string) {
		const old = rows.find((c) => c.id === id);
		if (!old) return;
		logMode = false;
		openComment(old);
		await menuGone();
		await startCompose({ anchor: anchorOf(old), at: (document.activeElement as HTMLElement) ?? { x: 200, y: 200 } });
	}

	async function save(body: string) {
		if (!pending || !shown) return;
		if (pending.about) return saveAnswer(body, pending.about, pending.anchor);
		const anchor: AnchorBody = { ...pending.anchor };
		if (kind === 'video') {
			const f = pending.anchor.frame ?? frame;
			anchor.frame = f;
			if (composeRange) anchor.range = [Math.min(composeRange[0], f), Math.max(composeRange[1], f)];
		}
		const result = await store.create(mutator, { item_id: shown.id, body, anchor }, writeAs === 'log');
		if (result.status === 'ok') {
			saved();
			const id = (result.data as { id?: string } | null)?.id;
			if (id) store.select(id);
		} else composeError = messageOf(result);
	}
	function saved() {
		composing = false;
		pending = null;
		draftText = '';
		area = false;
	}

	async function saveAnswer(body: string, about: NonNullable<Pending['about']>, anchor: AnchorBody) {
		const p = `/api/projects/${encodeURIComponent(data.id)}`;
		const input = { item_id: about.item, body, anchor };
		const result = await mutator.run<{ id?: string }>(
			() =>
				about.log
					? sendJson(fetch, 'POST', `${p}/versions/${encodeURIComponent(data.version.id)}/logged-comments`, { ...input, reopens: about.id })
					: about.made
						? sendJson(fetch, 'POST', `${p}/comments/${encodeURIComponent(about.id)}/reopen`, input)
						: sendJson(fetch, 'POST', `${p}/versions/${encodeURIComponent(data.version.id)}/comments`, input),
			{
				invalidate: false,
				// Still busy while the list is read: the next answer must see this comment.
				onOk: async (d) => {
					if (!about.made && d?.id) {
						memory.wanted = { ...memory.wanted, [d.id]: about.id };
						memory.fine = memory.fine.filter((x) => x !== about.id);
					}
					await store.refresh();
				}
			}
		);
		if (result.status === 'error') {
			composeError = messageOf(result);
			return;
		}
		if (result.status !== 'ok') return;
		composing = false;
		pending = null;
		stepper?.next();
	}

	/** Hide the box and keep what was typed (Escape, a click outside, another item). */
	function hide() {
		composing = false;
		pending = null;
		area = false;
	}
	/** Discard: close and forget the text. */
	function cancel() {
		const answer = !!pending?.about;
		hide();
		if (!answer) draftText = '';
	}

	function onrangekey(which: 'in' | 'out') {
		if (!composing) return;
		const [a, b] = composeRange ?? [frame, frame];
		composeRange = which === 'in' ? [frame, Math.max(b, frame)] : [Math.min(a, frame), frame];
	}

	/** Show a comment: its item (or the slot it has on this version), then its frame. */
	function openComment(c: Comment) {
		if (board && isStudioComment(c) && c.version_id !== data.version.id) {
			void goto(`${base}/${c.version_id}?all=1&item=${c.file_id}&comment=${c.id}`);
			return;
		}
		const item = items.find((i) => i.id === c.item_id) ?? items.find((i) => i.slot_name === c.slot_name);
		if (!item) return;
		comparing = false;
		const here = item.file.id === current;
		if (!here) select(item.file.id);
		if (c.anchor.frame == null) return;
		const f = Math.min(c.anchor.frame, Math.max(0, (item.file.frame_count ?? 1e9) - 1));
		if (here && stageRef) stageRef.seek(f);
		else pendingSeek = f;
	}

	/** A change is on the screen of the stepper: show it, and it counts as looked at. */
	function showChange(c: Change) {
		const row = [...rows, ...earlierRows].find((x) => x.id === c.id);
		store.select(c.id);
		if (row) openComment(row);
		looked(c.id);
	}
	function looked(id: string) {
		if (!memory.looked.includes(id)) memory.looked = [...memory.looked, id];
	}
	// On a laptop: choosing a change in the list or on the picture displays it.
	$effect(() => {
		const id = store.selected;
		if (id) untrack(() => changes.some((c) => c.id === id) && looked(id));
	});
	/** S8: many changes on one still: once it was shown, all that are unanswered on it at once. Not for a
	 *  film or a model: opening one does not show every frame or side. */
	const allGoodFor = (item: string) => {
		const it = items.find((i) => i.slot_name === item);
		if (!mayAnswer || it?.file.media_kind !== 'image' || !memory.opened.includes(it.id)) return [];
		const open = changes.filter((c) => c.item === item && c.made && c.answer === null);
		return open.length >= 3 ? open.map((c) => c.id) : [];
	};
	async function allGood(ids: string[]) {
		const p = `/api/projects/${encodeURIComponent(data.id)}/comments`;
		const put = async (verified: boolean) => {
			let last!: Response;
			for (const id of ids) {
				last = await sendJson(fetch, 'PUT', `${p}/${encodeURIComponent(id)}/verdict`, { verified });
				if (!last.ok) break;
			}
			return last;
		};
		const result = await mutator.run(() => put(true), {
			invalidate: false,
			done: `${ids.length} changes look good`,
			undo: async () => {
				const res = await put(false);
				void store.refresh();
				return res;
			}
		});
		if (result.status === 'error') toast(messageOf(result), 'error');
		await store.refresh();
	}
	/** Another answer after "Not yet" or "Still want it": the unsent comment goes, the new answer stands, Undo
	 *  brings the comment back. Returns why not, or ''. */
	async function changeAnswer(c: Change): Promise<string> {
		const draft = rows.find((r) => isUnsent(r) && !isStudioComment(r) && (r.reopens === c.id || memory.wanted[r.id] === c.id));
		if (!draft) return 'This one was sent back to the studio already.';
		if (!draft.mine) return `${authorName(draft)} asked for this again. Only they can take that comment back.`;
		const p = `/api/projects/${encodeURIComponent(data.id)}`;
		const again = { item_id: draft.item_id, body: draft.body, anchor: anchorOf(draft) };
		const verdict = (verified: boolean) => sendJson(fetch, 'PUT', `${p}/comments/${encodeURIComponent(c.id)}/verdict`, { verified });
		const result = await mutator.run(
			async () => {
				const gone = await sendJson(fetch, 'DELETE', `${p}/comments/${encodeURIComponent(draft.id)}`);
				return gone.ok && c.made ? verdict(true) : gone;
			},
			{
				invalidate: false,
				done: 'Your comment on it is taken back',
				onOk: () => store.refresh(),
				undo: async () => {
					// Reopening clears the "looks good" mark by itself.
					const res = c.made
						? await sendJson(fetch, 'POST', `${p}/comments/${encodeURIComponent(c.id)}/reopen`, again)
						: await sendJson(fetch, 'POST', `${p}/versions/${encodeURIComponent(data.version.id)}/comments`, again);
					if (res.ok && !c.made) {
						const { id } = (await res.clone().json()) as { id: string };
						memory.wanted = { ...memory.wanted, [id]: c.id };
						memory.fine = memory.fine.filter((x) => x !== c.id);
					}
					void store.refresh();
					return res;
				}
			}
		);
		if (result.status === 'ok') {
			if (!c.made) fine(c.id, true);
			return '';
		}
		// Half of it may have happened: show what is true now.
		await store.refresh();
		return messageOf(result);
	}
	function fine(id: string, on: boolean) {
		memory.fine = on ? [...memory.fine, id] : memory.fine.filter((x) => x !== id);
		looked(id);
	}

	// A seek waiting for the item's player (deep links, the list).
	$effect(() => {
		const n = pendingSeek;
		if (n == null || !stageRef || manifest?.file_id !== stageFile) return;
		pendingSeek = null;
		stageRef.seek(n);
	});

	// `?comment=<id>`: select it and show its frame, once per address.
	let opened = '';
	$effect(() => {
		const id = page.url.searchParams.get('comment');
		const key = `${data.version.id} ${id}`;
		if (!id || opened === key) return;
		untrack(() => {
			const c = rows.find((x) => x.id === id);
			if (!c) return;
			opened = key;
			store.select(id);
			openComment(c);
		});
	});

	// Another item hides a half-written comment (its text is kept); not while an answer brings its own item.
	$effect(() => {
		void current;
		untrack(() => {
			if (composing && !pending?.about) hide();
		});
	});

	// ---- 3D ---------------------------------------------------------------------------------

	const pinnable = $derived(kind === 'model' && !!manifest?.sources.some((s) => s.rendition === 'glb_web' && s.rendition_id));
	const pinMarkers = $derived<PinMarker[]>(
		kind === 'model'
			? shownComments
					.filter((c) => c.anchor.kind === 'pin' && c.anchor.pin)
					.map((c) => ({
						id: c.id,
						number: numbers.get(c.id) ?? null,
						pin: c.anchor.pin as unknown as PinData,
						label: `Comment ${numbers.get(c.id) ?? ''}${isUnsent(c) ? ', not sent yet,' : ''} by ${authorName(c)}`
					}))
			: []
	);
	const selectedPin = $derived(store.selected && pinMarkers.some((m) => m.id === store.selected) ? store.selected : null);
	const studioTools = $derived(data.side === 'studio' && can.has('version.upload') && !data.previewing);

	async function onpin(pin: PinData, at?: { x: number; y: number }) {
		if (document.fullscreenElement) {
			await stageRef?.leaveFullscreen();
			await new Promise((r) => setTimeout(r, 150));
		}
		await startCompose({ anchor: { kind: 'pin', pin } as unknown as AnchorBody, at: at ?? { x: 24, y: 120 } });
	}

	async function saveLook(look: { lighting: LookSetting['lighting']; exposure: number }) {
		const file = shown?.file.id;
		if (!file) return;
		const url = `/api/projects/${encodeURIComponent(data.id)}/files/${encodeURIComponent(file)}/model-view`;
		const result = await mutator.run(() => sendJson(fetch, 'PUT', url, look), {
			done: 'Clients now see the model with this lighting.',
			invalidate: false
		});
		if (result.status === 'ok') await handle?.refresh();
	}

	// ---- The box's words --------------------------------------------------------------------

	const cost = $derived(clientPanel && withStudio && !pending?.about ? roundCost(clientPanel, contact?.name ?? 'the studio') : '');
	const composerWhere = $derived(
		pending && shown
			? whereText(
					{ slot_name: shown.slot_name, anchor: { ...pending.anchor, range: composeRange ?? pending.anchor.range ?? null, fps: shown.file.fps ?? null } as never },
					shown.file.fps
				)
			: ''
	);
	const composerTitle = $derived(
		!pending?.about ? undefined : pending.about.log ? 'What does the client still want?' : pending.about.made ? 'What is still missing?' : 'What do you still want?'
	);
	const composerLabel = $derived(composerTitle ?? 'New comment');

	const closedWhy = $derived.by(() => {
		if (mayWrite) return '';
		switch (store.composer.reason) {
			case 'cannot_comment':
				return 'Your role can read comments but not add them.';
			case 'not_current_review':
				// The strip on the picture says it already.
				return '';
			default:
				return '';
		}
	});
	const older = $derived(!!store.currentVersion && store.currentVersion.id !== data.version.id && (!studio || sv?.visibility === 'shared'));
	/** Decision 6: shown until the first comment. */
	const hint = $derived(
		data.side === 'client' && canMark && !composing && manifest?.file_id === current && (markable || pinnable) && !rows.some((c) => c.mine) && changes.length === 0
	);

	// ---- The studio's facts -----------------------------------------------------------------

	/** The studio's one line over the list: which round, how many comments, how far they are. */
	const stateLine = $derived(data.side === 'studio' && panel && isStudioPanel(panel) ? studioStateLine({ panel, comments: rows }) : '');
	const studioMilestone = $derived(data.side === 'studio' ? (data.milestone as StudioMilestone | null) : null);
	/** The one person the milestone is with (its people and its tasks' people together). */
	const person = $derived.by(() => {
		const m = studioMilestone;
		if (!m || !can.has('people.view_artist_names')) return null;
		const all = new Map((m.assignees ?? []).map((p) => [p.user_id, p]));
		for (const t of m.tasks ?? []) {
			const a = (t as { assignee?: { user_id?: string | null; name: string } | null }).assignee;
			if (a?.user_id) all.set(a.user_id, { user_id: a.user_id, name: a.name });
		}
		return all.size === 1 ? [...all.values()][0] : null;
	});
	let fixedCount = $state<{ made: number; total: number } | null>(null);
	const acts = $derived(
		sv ? versionActions(sv, { caps: can, milestoneKind: (data.milestone?.kind ?? 'review') as MilestoneKind, archived: data.project.archived, readOnly: !writable }) : null
	);
	const studioFacts = $derived(
		sv && data.side === 'studio'
			? {
					final: sv.kind === 'final',
					shared: sv.visibility === 'shared',
					company: data.project.client_company_name,
					madeBy: sv.created_by,
					madeOn: instantDay(sv.created_at) === istToday() ? 'today' : rowDay(instantDay(sv.created_at)),
					mayShare: !!acts?.share,
					shareBlocked: acts?.shareBlocked ?? '',
					fixed: fixedCount,
					mayAssign: writable && can.has('comment.assign'),
					uploading: sv.uploading ?? [],
					qcFacts: {
						qc: sv.qc ?? null,
						required: data.project.qc_required,
						shareBy: data.project.share_by === 'lead' ? ('lead' as const) : ('artist' as const),
						role: can.has('version.share') ? ('lead' as const) : ('artist' as const),
						mayShare: sv.may_share,
						mayAsk: sv.may_ask_qc,
						askedByMe: !!sv.qc && sv.qc.asked_by === data.me.display_name,
						everShared: sv.ever_shared,
						internal: data.milestone?.kind === 'internal',
						waitMine: !!sv.share_pending?.asked_by_me,
						shared: sv.share_pending ? ('waiting' as const) : ('no' as const),
						waitDue: sv.share_pending?.due_at,
						mayUndo: !!sv.share_pending && (sv.share_pending.asked_by_me || can.has('version.share'))
					},
					mayUpload: writable && can.has('version.upload'),
					givenOn: sv.shared_at ? rowDay(instantDay(sv.shared_at)) : ''
				}
			: null
	);
	let choosing = $state(false);

	// ---- QC: the checker's box ----------------------------------------------------------------

	const qc = $derived(sv?.qc ?? null);
	const qcMine = $derived(!!qc?.checker_is_me);
	// The checker's request can end under them (taken back, files changed): the page asks again now and then.
	$effect(() => {
		if (!qcMine || qc?.state !== 'asked') return;
		const id = setInterval(() => void invalidate('app:versions').catch(() => {}), 15_000);
		return () => clearInterval(id);
	});
	/** Words wait in the checker's box: the box stays after the request ended, with a line saying why. */
	let qcHolding = $state(false);
	onMount(() => (qcHolding ||= readDraft(data.viewer, `qc:${data.version.id}`) !== ''));
	const checking = $derived(checkingNow(qc, qcHolding));
	/** The checker already wrote a studio comment here since being asked ("Needs work" wants words). */
	const qcWrote = $derived(
		!!qc && rows.some((c) => isStudioComment(c) && c.side === 'studio' && c.version_id === data.version.id && c.author.user_id === me && Date.parse(c.created_at) >= Date.parse(qc.asked_at))
	);
	/** Post the checker's comment on the whole draft; '' when saved, else the refusal in words. */
	async function qcSave(body: string): Promise<string> {
		const first = items[0];
		if (!first) return 'This draft has no files to comment on.';
		const result = await store.create(mutator, { item_id: first.id, body, anchor: { kind: 'whole', frame: null } }, false);
		if (result.status === 'ok') return '';
		return messageOf(result) || 'Another change was still being saved. Press it again.';
	}

	// ---- Small things around it -------------------------------------------------------------

	let factsOpen = $state(false);
	let keysOpen = $state(false);
	let roundsOpen = $state(false);
	let drawer = $state(false);
	let seeAll = $state(false);
	let stepAt = $state(0);
	let lift = $state(0);
	// Another version in the same room: nothing of the last one stands while this one's is read.
	// svelte-ignore state_referenced_locally
	let roomOf = data.version.id;
	$effect.pre(() => {
		const id = data.version.id;
		if (id === roomOf) return;
		roomOf = id;
		untrack(() => {
			panel = null;
			requests = [];
			stepAt = 0;
			seeAll = choosing = false;
			qcHolding = readDraft(data.viewer, `qc:${id}`) !== '';
			if (composing) hide();
		});
	});
	const stepping = $derived(phone && mayAnswer && changes.length > 0 && !seeAll);

	const studioItem = $derived(studio && shown ? (shown as ItemStudio) : null);
	const status = $derived(studioItem ? fileStatus(studioItem.file) : null);
	const KIND_NAME: Record<string, string> = { video: 'Video', image: 'Image', model: '3D model', document: 'Document' };

	async function copyLink() {
		try {
			await navigator.clipboard.writeText(`${window.location.origin}${base}/${data.version.id}`);
			toast('Link copied');
		} catch {
			toast('The link could not be copied here. Copy it from the address bar.', 'error');
		}
	}
	const menu = $derived.by<MenuEntry[]>(() => {
		const out: MenuEntry[] = [];
		if (studio && can.has('version.view_internal')) {
			out.push(
				board
					? { label: 'Only this version’s comments', href: `${base}/${data.version.id}?item=${current ?? ''}` }
					: { label: "All the project's comments", href: `${base}/${data.version.id}?all=1` }
			);
			out.push({ label: 'Review rounds', onselect: () => (roundsOpen = true) });
		}
		if (studio) {
			if (sv?.visibility === 'shared') out.push({ label: 'Copy the link for the client', onselect: () => void copyLink() });
			out.push({ label: 'All versions', href: base });
		}
		if (shown) out.push({ label: 'About this file', onselect: () => (factsOpen = true) });
		if (!coarse) out.push({ label: 'Keyboard shortcuts', onselect: () => (keysOpen = true) });
		return out;
	});
	const strip = $derived(
		items.map((i) => ({
			id: i.file.id,
			name: i.slot_name,
			kind: i.file.media_kind,
			thumb: thumbs[i.file.id] ?? null,
			comments: rows.filter((c) => c.item_id === i.id && !c.whole_version).length,
			approved: !!panel?.approved_items?.includes(i.id) || memory.approve.includes(i.id)
		}))
	);
	const overlayText = $derived(comparing ? (compareWith?.label ?? '') : '');
	const KEYS: [string, string][] = [
		['Tab, then Enter on the picture', 'Comment with the keyboard'],
		['J / K', 'Next or previous comment'],
		// Says what it does, not the button's name (UI audit 23 Dec, 69).
		['C', 'Show the version before (hold, or press again)'],
		['+ / − / 0', 'Zoom in, out, fit'],
		['Space or Alt and drag', 'Move the zoomed picture'],
		['Ctrl + Enter', 'Add the comment']
	];
</script>

<svelte:head>
	<title>{milestoneName}, {label} · {data.project.name} · Xperienz</title>
</svelte:head>

<div class="room" class:drawer data-testid="review-page" lang="en" style:transform={lift > 0 ? `translateY(-${lift}px)` : undefined}>
	<h1 class="sr-only" data-testid="review-title">{title}{data.version.label ? `, ${data.version.label}` : ''}</h1>

	{#if items.length === 0}
		<p class="empty" data-testid="no-items">
			{#if sv?.visibility === 'shared'}
				This version is shared but has no files, so the client sees it empty. If an Admin deleted this project's
				media, an Admin can restore it from the project page for 30 days; otherwise add files or take the version back.
				<a href={base}>All versions</a>
			{:else}
				This version has no files yet. {#if studio}<a href={base}>Add files</a>{/if}
			{/if}
		</p>
	{:else}
		<div class="left" style:--shape={shown?.file.width && shown.file.height ? shown.file.height / shown.file.width : 0.75}>
			<section class="stage-area" class:no-preview={noPreviewHere} aria-label="Viewer">
				{#if older && store.currentVersion}
					<p class="strip-note" data-testid="earlier-version">
						Earlier version. <a href="{base}/{store.currentVersion.id}">Go to Version {store.currentVersion.client_number}</a>
					</p>
				{/if}
				<div class="stage-box">
					{#if problem}
						<div class="stage-message" role="alert">
							<p>{problem}</p>
							<button type="button" class="btn quiet" onclick={() => again++}>Try again</button>
						</div>
					{:else if manifest && manifest.file_id === stageFile}
						<MediaStage
							room
							{marking}
							kept={shown ? keptFor(shown.slot_id) : undefined}
							pins={pinMarkers}
							pinMode={canMark && pinnable}
							{onpin}
							onselectpin={(id) => store.select(id)}
							{selectedPin}
							{studioTools}
							onsavelook={saveLook}
							bind:this={stageRef}
							{manifest}
							refresh={() => handle?.refresh() ?? Promise.resolve()}
							label={shown?.slot_name ?? 'Media'}
							bind:frame
							bind:exact
							{ticks}
							range={shownRange}
							{onrangekey}
						>
							{#snippet noPreview()}
								{#if mayDownload}
									<button type="button" class="btn quiet" onclick={downloadShown} data-testid="no-preview-download"
										><Icon path={DOWNLOAD} size={18} />Download the file</button
									>
									{#if fileProblem}<p role="alert">{fileProblem}</p>{/if}
								{:else if askFile && contact}
									<a class="btn quiet" href={askFile} data-testid="no-preview-ask">Email {firstName(contact.name)} for the file</a>
								{/if}
							{/snippet}
							{#snippet overlay(box: ContentBox)}
								{#if !comparing}
									<MarkerLayer
										comments={shownComments}
										{box}
										{numbers}
										frame={kind === 'video' ? frame : null}
										selected={store.selected}
										pending={pending && (pending.anchor.frame == null || pending.anchor.frame === frame) ? pending.anchor : null}
										onselect={(id) => {
											store.select(id);
											drawer = phone ? drawer : false;
										}}
									/>
								{/if}
								<AnnotationLayer
									bind:this={layer}
									mode={canMark && markable ? 'point' : 'off'}
									{box}
									where={kind === 'video' ? `, frame ${frame + 1}` : ''}
									{onplace}
								/>
							{/snippet}
						</MediaStage>
					{:else}
						<div class="stage-message" role="status"><p>Loading {shown?.slot_name ?? 'the picture'}</p></div>
					{/if}
					{#if overlayText}<p class="badge" data-testid="before-badge">{overlayText}</p>{/if}
					{#if hint && !comparing}<p class="badge hint" aria-hidden="true" data-testid="tap-hint">Tap the spot to comment</p>{/if}
				</div>
			</section>
			{#if compareNote && comparing}<p class="compare-note" role="status">{compareNote}</p>{/if}
			{#if items.length > 1 || compareWith}
				<div class="under">
					{#if items.length > 1}
						<ItemStrip items={strip} {current} label="Items in {label}" onselect={select} onneed={needThumbs} />
					{/if}
					<div class="tools">
						{#if compareWith}<CompareToggle bind:comparing otherLabel={compareWith.label} />{/if}
						{#if mayTick && shown}
							{@const blocked = unsentOn(shown.id)}
							<label class="approve-one" class:blocked title={blocked ? 'There is an unsent comment on it' : undefined}>
								<input
									type="checkbox"
									checked={memory.approve.includes(shown.id) && !blocked}
									disabled={blocked}
									onchange={(e) => tickItem(e.currentTarget.checked)}
									data-testid="approve-item"
								/>
								<span>Approve this one</span>
							</label>
						{:else if approvedItem && items.length > 1}
							<p class="approved" data-testid="item-approved">Approved</p>
						{/if}
					</div>
				</div>
			{/if}
		</div>

		<button type="button" class="btn quiet drawer-button" aria-expanded={drawer} onclick={() => (drawer = !drawer)} data-testid="open-drawer">
			{drawer ? 'Close comments' : `Comments (${rows.length})`}
		</button>

		<aside class="right" aria-label="Comments">
			<div class="scroll" data-comments-scroll>
				<div class="head">
					<!-- UX 10.10: in a check, the checker's one box is at the foot (studio only): no second box here. -->
					{#if mayWrite && shown && !(checking.box && qc)}
						<!-- The kit's plus and a full-size target (not a typed "+" on a 28 px button: UI audit 24 Dec, no. 20). -->
						<button type="button" class="btn quiet add-general" data-testid="comment-whole" onclick={(e) => commentWhole(e.currentTarget)}><Icon path={PLUS} size={18} />Add a general comment</button>
						{#if kind === 'video'}<span class="sr-only" data-testid="exact-readout">{exact ? 'Exact frame' : 'Frame from the player'}</span>{/if}
					{:else if closedWhy}
						<p data-testid="composer-closed">{closedWhy}</p>
					{/if}
					<span class="grow"></span>
					{#if board}<span class="scope" data-testid="whole-project">Whole project</span>{/if}
					{#if seeAll && phone && mayAnswer && changes.length > 0}
						<button type="button" class="btn text" onclick={() => (seeAll = false)}>One by one</button>
					{/if}
					<OverflowMenu label="More for {label}" items={menu} testid="room-menu" />
				</div>
				{#if phone && dueText && clientPanel && clientPanel.drafts.length > 0}<p class="line" data-testid="client-due-top">{dueText}</p>{/if}
				{#if stateLine}<p class="line" data-testid="studio-state">{stateLine}</p>{/if}
				{#if data.side === 'studio' && data.previewing}<p class="line" data-testid="preview-note">You're previewing, so comments can be read but not changed.</p>{/if}
				{#each board ? board.requests : requests as r (r.id)}
					<RequestCard projectId={data.id} requestId={r.id} label={r.label} canDecide={writable && can.has('extra_round.decide')} ondecided={() => {
						refreshed();
						void actions?.refresh();
					}} />
				{/each}
				{#if sv && sv.kind === 'review' && sv.visibility !== 'shared' && !board}
					<AddressesPicker projectId={data.id} versionId={data.version.id} readOnly onview={(v) => (fixedCount = v)} />
				{/if}
				{#if stepping}
					<ChangeStepper
						bind:this={stepper}
						bind:at={stepAt}
						{changes}
						projectId={data.id}
						{mayAnswer}
						onshow={showChange}
						onnotyet={(id) => void notYet(id)}
						onfine={fine}
						onchangeanswer={changeAnswer}
						{allGoodFor}
						onallgood={allGood}
						onanswered={() => void store.refresh()}
						onall={() => (seeAll = true)}
					/>
				{:else}
					<CommentPanel
						{store}
						side={data.side}
						items={panelItems}
						shownItem={shown?.id ?? null}
						{numbers}
						{changes}
						{mayAnswer}
						hint={commentHint(data.side, !!clientPanel?.powers.comment, store.comments.length, clientPanel?.approved ? { contact: contact?.name } : null, coarse ? 'Tap' : 'Click', !(manifest && manifest.file_id === stageFile && manifest.sources.length === 0))}
						rows={board?.comments}
						rounds={board?.rounds ?? [...waitingRounds].map((id) => ({ id, number: 0, milestone_name: '', extra_status: 'pending' }))}
						people={data.side === 'studio' ? data.people : null}
						{me}
						mayAssign={writable && can.has('comment.assign')}
						bind:choosing
						onopen={openComment}
						onnotyet={(id) => void notYet(id)}
						onfine={fine}
						onchangeanswer={changeAnswer}
						{allGoodFor}
						onallgood={allGood}
						onanswered={refreshed}
						onlog={writable && store.mayLog && store.log.allowed ? (id) => void notYet(id, true) : undefined}
						onnote={writable && store.composer.allowed ? (id) => void noteAt(id) : undefined}
					/>
				{/if}
			</div>
			{#if checking.box && qc}
				{#key data.version.id}
					<QcBar
						projectId={data.id}
						versionId={data.version.id}
						{qc}
						hasComment={qcWrote}
						bind:holding={qcHolding}
						userId={me}
						onsave={qcSave}
						// A checker from outside the project loses the room with the answer, so nothing here reloads: back to My work.
						onanswered={() => void goto('/my-work')}
					/>
				{/key}
			{/if}
			{#if !checking.answering}
			{#key data.version.id}
				<ReviewActions
					bind:this={actions}
					bind:panel
					bind:contact
					bind:dueText
					projectId={data.id}
					projectName={data.project.name}
					versionId={data.version.id}
					versionLabel={label}
					{milestoneName}
					comments={listedComments}
					rawComments={rows}
					signature="{store.composer.reason ?? ''}|{[...disagreed].join()}|{sv?.visibility ?? ''}"
					currentVersion={store.currentVersion}
					items={listedItems}
					{changes}
					opened={unopened.length === 0}
					{unopened}
					ticked={tickedItems}
					{disagreed}
					{studioFacts}
					{person}
					people={data.side === 'studio' ? data.people : null}
					{me}
					{waitingRounds}
					onadd={() => commentWhole()}
					onwrite={writeForClient}
					onchoose={() => (choosing = true)}
					onchanged={refreshed}
					onsent={() => (memory.approve = [])}
					onrequests={(rs) => (requests = rs)}
				/>
			{/key}
			{/if}
		</aside>

		{#snippet composer()}
			<Composer
				mode={writeAs}
				title={composerTitle}
				where={composerWhere}
				{cost}
				video={kind === 'video' && !pending?.about}
				{frame}
				bind:range={composeRange}
				bind:area
				mayArea={coarse && markable && pending?.anchor.kind === 'point' && !pending.about}
				mayLog={studio && store.mayLog && store.log.allowed && store.composer.allowed && !pending?.about}
				onmode={(log) => (logMode = log)}
				busy={mutator.busy}
				error={composeError}
				initial={pending?.about ? '' : draftText}
				{restored}
				optional={!!pending?.about?.made && !pending.about.log}
				saveLabel={pending?.about ? 'Next' : 'Add'}
				placeholder={pending?.about ? (data.side === 'client' && contact ? `${contact.name.split(' ')[0]} may ask if you leave it empty` : '') : 'What should change?'}
				onbody={(t) => {
					if (pending && !pending.about) draftText = t;
				}}
				onsave={save}
				onhide={hide}
				oncancel={cancel}
			/>
		{/snippet}
		{#if pending && phone}
			<ComposerSheet label={composerLabel} at={pending.at} onclose={hide} onlift={(px) => (lift = px)}>
				{@render composer()}
			</ComposerSheet>
		{:else if pending}
			<!-- The picture stays usable: another click moves the mark, the player's keys set the stretch. -->
			<Popover
				bind:open={composing}
				label={composerLabel}
				anchor={pending.at}
				side="right"
				align="start"
				keepOpenWithin={'[data-testid="media-stage"]'}
				onOpenChange={(o) => {
					if (!o) hide();
				}}
			>
				{@render composer()}
			</Popover>
		{/if}
	{/if}
</div>

<RoundsDialog
	bind:open={roundsOpen}
	projectId={data.id}
	canMarkNotCounted={writable && can.has('round.mark_not_counted')}
	onchanged={() => {
		refreshed();
		void actions?.refresh();
	}}
/>
<Dialog bind:open={keysOpen} title="Keyboard shortcuts" size="sm">
	<dl class="facts">
		{#each [...KEYS, ...(kind === 'video' ? VIDEO_SHORTCUTS : [])] as [keys, what] (keys)}<div><dt>{keys}</dt><dd>{what}</dd></div>{/each}
	</dl>
	<div class="ui-dialog__actions"><button type="button" class="btn quiet" onclick={() => (keysOpen = false)}>Close</button></div>
</Dialog>
<Dialog bind:open={factsOpen} title={shown?.slot_name ?? 'File'} size="md">
	{#if shown}
		<dl class="facts" data-testid="file-details">
			<div><dt>Kind</dt><dd>{KIND_NAME[shown.file.media_kind] ?? 'File'}</dd></div>
			{#if shown.file.width && shown.file.height}<div><dt>Size</dt><dd>{shown.file.width} × {shown.file.height}</dd></div>{/if}
			{#if shown.file.duration_ms}<div><dt>Length</dt><dd>{formatDuration(shown.file.duration_ms)}</dd></div>{/if}
			{#if shown.file.fps}
				<div><dt>Frame rate</dt><dd>{(shown.file.fps.num / shown.file.fps.den).toFixed(3).replace(/\.?0+$/, '')} fps</dd></div>
			{/if}
			{#if studioItem}
				<div><dt>File</dt><dd>{studioItem.file.original_name}</dd></div>
				<div><dt>File size</dt><dd>{formatBytes(studioItem.file.size_bytes)}</dd></div>
				{#if status}<div><dt>Status</dt><dd>{status.label}{status.reason ? `: ${status.reason}` : ''}</dd></div>{/if}
				{#if studioItem.carried_from_version_id}
					{@const from = (data.siblings as VersionStudio[]).find((v) => v.id === studioItem.carried_from_version_id)}
					<div><dt>Same as</dt><dd>{from ? (from.client_number ? `Version ${from.client_number}` : `Draft ${from.number}`) : 'an earlier version'}</dd></div>
				{/if}
				{#if studioItem.file.flags.length > 0}
					<div><dt>Notes</dt><dd>{#each flagSentences(studioItem.file.flags) as sentence (sentence)}<p>{sentence}</p>{/each}</dd></div>
				{/if}
			{/if}
		</dl>
	{/if}
	<div class="ui-dialog__actions"><button type="button" class="btn quiet" onclick={() => (factsOpen = false)}>Close</button></div>
</Dialog>

<style>
	/* The room takes the whole window under the head: nothing scrolls but the comments and the strip.
	   The page never scrolls, so it keeps no room for a scrollbar either (an empty strip otherwise). */
	:global(html:has(.room)) {
		scrollbar-gutter: auto;
	}
	:global(body:has(.room)) {
		height: 100dvh;
		overflow: hidden;
	}
	:global(body > div:has(.room)) {
		/* The document's wrapper says display: contents in its own style. */
		display: flex !important;
		flex-direction: column;
		height: 100dvh;
	}
	:global(.app:has(.room)) {
		flex: 1;
		min-height: 0;
		display: flex;
		flex-direction: column;
	}
	:global(.app:has(.room) > header) {
		flex: none;
	}
	:global(main.content:has(.room)) {
		flex: 1;
		min-height: 0;
		display: grid;
		grid-template: minmax(0, 1fr) / minmax(0, 1fr);
		width: 100%;
		max-width: none;
		padding: 0;
	}
	.room {
		position: relative;
		display: grid;
		grid-template: minmax(0, 1fr) / minmax(0, 1fr) var(--comments);
		min-height: 0;
	}
	.left {
		display: flex;
		flex-direction: column;
		min-width: 0;
		min-height: 0;
		padding: var(--space-4) var(--space-4) var(--space-2);
		background: var(--stage);
	}
	.stage-area {
		flex: 1;
		display: flex;
		flex-direction: column;
		min-height: 0;
	}
	.stage-box {
		position: relative;
		flex: 1;
		min-height: 0;
	}
	.stage-message {
		display: grid;
		place-content: center;
		justify-items: center;
		gap: var(--space-3);
		height: 100%;
		padding: var(--space-5);
		text-align: center;
		color: var(--text-2);
	}
	.stage-message p,
	.line,
	.head p {
		margin: 0;
	}
	.strip-note {
		margin: 0 0 var(--space-2);
		padding: var(--space-2) var(--space-4);
		background: var(--surface-2);
		color: var(--text-strong);
		text-align: center;
	}
	.strip-note a {
		display: inline-flex;
		align-items: center;
		min-height: 28px;
	}
	.badge {
		position: absolute;
		top: var(--space-3);
		left: 50%;
		transform: translateX(-50%);
		margin: 0;
		padding: var(--space-1) var(--space-3);
		border-radius: var(--radius-s);
		background: rgb(20 20 20 / 0.82);
		color: #fff;
		font: var(--t-label);
		pointer-events: none;
		z-index: 5;
		white-space: nowrap;
	}
	.compare-note {
		margin: var(--space-1) 0 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.under {
		display: flex;
		align-items: center;
		gap: var(--space-4);
		min-height: 68px;
		padding-top: var(--space-2);
		min-width: 0;
	}
	.tools {
		display: flex;
		flex: none;
		align-items: center;
		gap: var(--space-3);
		margin-left: auto;
	}
	.approve-one {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
		color: var(--text-strong);
		cursor: pointer;
	}
	.blocked {
		color: var(--text-2);
		cursor: default;
	}
	.approved {
		margin: 0;
		color: var(--success);
	}
	.right {
		display: flex;
		flex-direction: column;
		min-width: 0;
		min-height: 0;
		border-left: 1px solid var(--border);
		background: var(--bg);
	}
	.scroll {
		position: relative;
		flex: 1;
		min-height: 0;
		overflow-y: auto;
		overscroll-behavior: contain;
	}
	.head {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 52px;
		padding: 0 var(--space-2) 0 var(--space-4);
	}
	.head .btn.text {
		flex: none;
		padding-left: 0;
	}
	.head .add-general {
		flex: none;
	}
	.head p,
	.scope,
	.line {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.line {
		padding: 0 var(--space-4) var(--space-2);
	}
	.grow {
		flex: 1;
	}
	.drawer-button {
		display: none;
	}
	.empty {
		grid-column: 1 / -1;
		max-width: var(--read);
		margin: var(--space-7) auto;
		padding: 0 var(--space-4);
	}
	.facts {
		display: grid;
		gap: var(--space-2);
		margin: 0;
	}
	.facts div {
		display: grid;
		grid-template-columns: minmax(7rem, 2fr) 3fr;
		gap: var(--space-3);
	}
	.facts dt {
		color: var(--text-2);
	}
	.facts dd {
		margin: 0;
		color: var(--text-strong);
		overflow-wrap: anywhere;
	}
	.facts p {
		margin: 0 0 var(--space-1);
	}
	@media (max-width: 1023px) {
		.room {
			--comments: 320px;
		}
		.left {
			padding: 0 0 var(--space-2);
		}
		.under {
			padding: var(--space-2) var(--space-3) 0;
		}
	}
	/* Phone: the picture edge to edge and pinned, the comments scroll under it. */
	@media (max-width: 767px) {
		.room {
			display: flex;
			flex-direction: column;
		}
		.left {
			flex: none;
			padding: 0;
		}
		.stage-area {
			flex: none;
			/* As high as the picture needs at full width, never more than the comments can spare. */
			height: clamp(180px, calc(100vw * var(--shape)), 42dvh);
		}
		.approve-one span {
			max-width: 4.2rem;
			font: var(--t-label);
		}
		.left:has(:global([data-kind='video'])) .stage-area {
			height: clamp(240px, calc(100vw * var(--shape) + 88px), 52dvh);
		}
		.left:has(:global([data-kind='model'])) .stage-area {
			height: 46dvh;
		}
		/* No preview: only the sentence and its button, so the comments keep the screen. */
		.left .stage-area.no-preview {
			height: auto;
		}
		.strip-note {
			margin: 0;
		}
		.under {
			min-height: 56px;
			padding: var(--space-1) var(--space-3);
			gap: var(--space-2);
			border-bottom: 1px solid var(--border);
			background: var(--bg);
		}
		.tools {
			gap: var(--space-2);
		}
		.right {
			flex: 1;
			border-left: 0;
		}
		.head {
			min-height: 48px;
		}
	}
	/* A phone on its side: the picture as high as the screen, the comments in a drawer. */
	@media (max-height: 479px) {
		.room {
			display: block;
		}
		.left,
		.stage-area {
			height: 100%;
			padding: 0;
		}
		.under {
			position: absolute;
			left: var(--space-2);
			bottom: var(--space-2);
			z-index: 6;
			min-height: 0;
			max-width: 60%;
			padding: 0;
			background: none;
			border: 0;
		}
		/* A film's and a model's own controls are at the foot. */
		.left:has(:global([data-kind='video'])) .under,
		.left:has(:global([data-kind='model'])) .under {
			top: var(--space-2);
			bottom: auto;
		}
		.under :global([data-testid='item-strip'] ul) {
			max-width: 260px;
		}
		.approve-one,
		.approved {
			padding: 0 var(--space-2);
			background: rgb(20 20 20 / 0.82);
			border-radius: var(--radius-input);
		}
		.drawer-button {
			display: inline-flex;
			position: absolute;
			top: var(--space-2);
			right: var(--space-2);
			z-index: 22;
			background: var(--surface-1);
		}
		.right {
			display: none;
		}
		.drawer .right {
			display: flex;
			position: absolute;
			inset: 0 0 0 auto;
			width: min(360px, 60vw);
			z-index: 20;
			padding-top: 56px;
			box-shadow: var(--shadow-float);
			/* A taller foot (D7's two buttons on two lines) scrolls inside the drawer, never the page. */
			overflow-y: auto;
		}
	}
</style>
