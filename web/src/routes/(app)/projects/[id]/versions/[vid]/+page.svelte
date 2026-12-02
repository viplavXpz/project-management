<!--
	The review page of one version. Desktop: the stage (about 70 %) with the filmstrip under it,
	and a panel with the version switcher, the comments and the shown file's details. Phone: the stage on top, the filmstrip as a row, the player's
	frame-step buttons, and a fixed bottom bar to move between items. Clients see their own
	numbering ("Version 1"), item names only, never file names or people.

	Comments (Plan 4 Slice A): "Mark on the picture" turns the stage into the annotation layer (a
	click places a point, a drag a rectangle, Enter starts the keyboard crosshair); the composer
	opens in a popover at the mark. "Comment on this frame / item" comments without a mark. Clients
	write drafts only their team sees; the studio writes internal notes, and with
	`client_decision.record` switches on "Log client feedback" to write the client's feedback down
	for a recorded round (D38). Writes go through the comment store (`invalidate: false`), so the
	player never reloads. Deep links `?item=<file>&comment=<id>` open the item, seek to the
	comment's frame and select it. Two regions belong to other slices: `slice B: actions` and
	`slice C: stage`.
-->
<script lang="ts">
	import { onMount, tick, untrack } from 'svelte';
	import { provideMutator, messageOf } from '$lib/ui/mutate.svelte';
	import Popover from '$lib/ui/Popover.svelte';
	import AnnotationLayer, { type PlacedMark } from '$lib/review/AnnotationLayer.svelte';
	import MarkerLayer from '$lib/review/MarkerLayer.svelte';
	import CommentPanel from '$lib/review/CommentPanel.svelte';
	import Composer from '$lib/review/Composer.svelte';
	import { keepDraft, readDraft } from '$lib/review/draft-store';
	import ComposerSheet from '$lib/review/ComposerSheet.svelte';
	import { leavesMarkMode, markModeAfterSave } from '$lib/review/review-rules';
	import { createCommentStore } from '$lib/review/store.svelte';
	import ReviewActions from '$lib/review/ReviewActions.svelte';
	import CompareToggle, { compareFrame } from '$lib/review/CompareToggle.svelte';
	import { setStudioContext } from '$lib/review/studio-context';
	import type { ListedComment, ListedItem } from '$lib/review/dialogs';
	import { markSummary } from '$lib/review/vocabulary';
	import { sendJson } from '$lib/api/client';
	import { authorName, type AnchorBody, type Comment } from '$lib/review/types';
	import type { LookSetting, PinData, PinMarker } from '$lib/review/pins';
	import type { ContentBox } from '$lib/review/anchors';
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { flagSentences } from '$lib/admin/errors';
	import Filmstrip, { type FilmstripItem } from '$lib/media/Filmstrip.svelte';
	import MediaStage from '$lib/media/MediaStage.svelte';
	import { formatBytes, formatDuration } from '$lib/media/format';
	import { ManifestError, fetchManifest, loadManifest, type ManifestHandle } from '$lib/media/manifest';
	import type { ItemClient, ItemStudio, MediaManifest, VersionClient, VersionStudio } from '$lib/media/types';
	import { KIND_LABEL, addYears } from '$lib/format';
	import {
		clientFullTitle,
		clientReviewVersions,
		clientTitle,
		fileStatus,
		shortDay,
		studioFullTitle,
		studioTitle,
		type MilestoneKind
	} from '$lib/project/versions';

	let { data } = $props();
	const mutator = provideMutator();

	const studio = $derived(data.side === 'studio');
	const items = $derived<(ItemStudio | ItemClient)[]>(data.version.items);
	// Clients: "Storyboard · Version 1", since every milestone counts its own versions (P-13). The
	// version names its milestone itself (D9), so an early-shared version of a never-sent plan has
	// its name too. The list and this page read that same name (P-6): never the plan's own copy,
	// which can differ.
	const milestoneName = $derived(
		data.side === 'client' ? (data.version as VersionClient).milestone_name : (data.milestone?.name ?? '')
	);
	const title = $derived(
		data.side === 'studio'
			? studioFullTitle(data.version as VersionStudio)
			: clientFullTitle(data.version as VersionClient, milestoneName)
	);
	const shortTitle = $derived(
		data.side === 'studio' ? studioTitle(data.version as VersionStudio) : clientTitle(data.version as VersionClient)
	);
	/** What the dialogs call this version: the client's number ("Version 3"), also for the studio recording for them. */
	const dialogLabel = $derived(
		(data.version as { client_number?: number | null }).client_number
			? `Version ${(data.version as { client_number: number }).client_number}`
			: shortTitle
	);

	/** The switcher: the milestone's versions the caller sees, newest first. */
	const switcher = $derived(
		data.side === 'studio'
			? (data.siblings as VersionStudio[])
					.slice()
					.sort((a, b) => b.number - a.number)
					.map((v) => ({ id: v.id, label: studioFullTitle(v), note: v.visibility === 'shared' ? 'Shared' : 'Internal' }))
			: clientReviewVersions(data.siblings as VersionClient[])
					.sort((a, b) => b.client_number - a.client_number)
					.map((v) => ({ id: v.id, label: clientTitle(v), note: v.shared_at ? `Shared ${shortDay(v.shared_at)}` : '' }))
	);

	const KIND_NAME: Record<string, string> = { video: 'Video', image: 'Image', model: '3D model', document: 'Document' };

	const filmstrip = $derived<FilmstripItem[]>(
		items.map((i) => ({ id: i.file.id, name: i.slot_name, kind: i.file.media_kind, thumb: thumbs[i.file.id] ?? null }))
	);

	// The item on stage: `?item=<file id>` keeps it across reloads and links.
	let current = $state<string | undefined>(undefined);
	$effect.pre(() => {
		const wanted = page.url.searchParams.get('item');
		const ids = items.map((i) => i.file.id);
		if (current && ids.includes(current)) return;
		current = wanted && ids.includes(wanted) ? wanted : ids[0];
	});
	const index = $derived(Math.max(0, items.findIndex((i) => i.file.id === current)));
	const shown = $derived(items[index] ?? null);

	// Compare (key C, slice E): the same item's file in the version before this one, at the same frame.
	let comparing = $state(false);
	const compareWith = $derived.by(() => {
		if (!shown) return null;
		const vs = data.siblings as (VersionStudio | VersionClient)[];
		const num = (v: VersionStudio | VersionClient) =>
			data.side === 'client' ? (v as VersionClient).client_number : (v as VersionStudio).number;
		const mine = num(data.version as VersionStudio | VersionClient);
		for (const v of vs.filter((x) => num(x) < mine).sort((a, b) => num(b) - num(a))) {
			const it = (v.items as (ItemStudio | ItemClient)[]).find((i) => i.slot_id === shown.slot_id);
			if (it) {
				return {
					label: data.side === 'client' ? clientTitle(v as VersionClient) : studioTitle(v as VersionStudio),
					fileId: it.file.id,
					frames: it.file.frame_count ?? null
				};
			}
		}
		return null;
	});
	/** The file on stage: the item's own, or its earlier version's while comparing. */
	const stageFile = $derived(comparing && compareWith ? compareWith.fileId : current);
	let compareNote = $state<string | null>(null);

	function select(id: string) {
		current = id;
		const url = new URL(page.url.href);
		url.searchParams.set('item', id);
		// A shallow, replacing navigation: the address changes, nothing reloads, scroll and focus
		// stay (`replaceState` is deprecated in SvelteKit 3, QA3-16).
		goto(url, { shallow: true, replace: true, state: {} }).catch(() => {
			// Before the router is ready: the item just isn't in the address.
		});
	}

	// Thumbnails for the whole filmstrip up front (QA3-8), not only once an item has been opened:
	// one signed manifest per ready file, fetched in the browser.
	$effect(() => {
		const project = data.id;
		const known = untrack(() => new Set(Object.keys(thumbs)));
		for (const i of items) {
			const id = i.file.id;
			if (known.has(id)) continue;
			if ('status' in i.file && i.file.status !== 'ready') continue;
			thumbs[id] = null;
			fetchManifest(fetch, project, id)
				.then((m) => {
					thumbs[id] = m.sources.find((s) => s.rendition === 'image_thumb')?.url ?? m.poster?.url ?? null;
				})
				.catch(() => {
					// The kind icon stays.
				});
		}
	});

	// The shown file's signed manifest, refreshed before its URLs expire.
	let manifest = $state<MediaManifest | null>(null);
	let problem = $state('');
	let frame = $state(0);
	let handle: ManifestHandle | null = null;
	let thumbs = $state<Record<string, string | null>>({});

	$effect(() => {
		const project = data.id;
		const file = stageFile;
		if (!file) return;
		let cancelled = false;
		problem = '';
		const keep = untrack(() => (comparing ? frame : 0));
		frame = 0;
		compareNote = null;
		if (keep > 0) {
			const kept = compareFrame(keep, untrack(() => compareWith?.frames));
			pendingSeek = kept.frame;
			compareNote = kept.note;
		}
		void loadManifest(fetch, project, file, { onChange: (m) => (manifest = m) })
			.then((h) => {
				if (cancelled) return h.dispose();
				handle = h;
				manifest = h.current;
				const m = h.current;
				thumbs[file] = m.sources.find((s) => s.rendition === 'image_thumb')?.url ?? m.poster?.url ?? null;
			})
			.catch((e) => {
				if (cancelled) return;
				manifest = null;
				problem =
					e instanceof ManifestError && e.status === 404
						? 'This file is no longer available. Reload the page to see the version as it is now.'
						: 'The file could not be loaded. Check your connection and try again.';
			});
		return () => {
			cancelled = true;
			handle?.dispose();
			handle = null;
		};
	});

	function step(delta: number) {
		const next = items[index + delta];
		if (next) select(next.file.id);
	}

	// -------------------------------------------------------------------------------------------
	// Comments
	// -------------------------------------------------------------------------------------------

	// One store per version. `data` is new after every reload (a live update asks for one), so the
	// store hangs on the version's name only: a new one would drop the selected comment (STUDIO-11).
	const storeFor = $derived(`${data.id} ${data.version.id} ${data.side}`);
	const store = $derived.by(() => {
		void storeFor;
		return untrack(() =>
			createCommentStore({
				project: data.id,
				version: data.version.id,
				side: data.side,
				fetch,
				initial: data.comments
			})
		);
	});
	$effect(() => store.start());

	// Slice E: the studio's controls inside each comment card read the page through a context.
	let waitingRounds = $state(new Set<string>());
	const myId = $derived(data.side === 'studio' ? data.me : '');
	const writable = $derived(data.side === 'studio' && !data.previewing);
	setStudioContext({
		get projectId() {
			return data.id;
		},
		get me() {
			return myId ?? '';
		},
		get mayAssign() {
			return writable && data.can.includes('comment.assign');
		},
		get mayResolveAny() {
			return writable && data.can.includes('comment.resolve_any');
		},
		get mayResolveOwn() {
			return writable && data.can.includes('comment.resolve_own');
		},
		get canSeeNames() {
			return data.can.includes('people.view_artist_names');
		},
		get waitingRounds() {
			return waitingRounds;
		},
		changed: () => void store.refresh()
	});
	/** Where a recorded decision can be dated from: the project was created at most a year later. */
	const recordMin = $derived(
		data.side === 'studio' && 'created_on' in data.project && data.project.created_on
			? addYears(data.project.created_on as string, -1)
			: undefined
	);

	let stageRef: MediaStage | undefined = $state();
	let exact = $state(false);
	let markMode = $state<'off' | 'point' | 'rect'>('off');
	/** Studio: the annotation tools write logged client feedback (D38). */
	let logMode = $state(false);
	let pending = $state<{ anchor: AnchorBody; at: { x: number; y: number } | HTMLElement } | null>(null);
	let composing = $state(false);
	let composeRange = $state<[number, number] | null>(null);
	let composeError = $state('');
	let pendingSeek = $state<number | null>(null);
	/** QA-1: text typed in a composer that was hidden (Escape, a click outside) comes back instead of vanishing. */
	let draftText = $state('');
	// CLIENT-6: the text also survives a sign-in (the session may end while someone types): it is
	// kept in this tab per person (XSEC-11) and version and comes back, prefilled, when the composer opens again.
	// svelte-ignore state_referenced_locally
	const draftVersion = data.version.id;
	// svelte-ignore state_referenced_locally
	const draftPerson = data.viewer;
	let draftKept = $state(false);
	onMount(() => {
		draftText = readDraft(draftPerson, draftVersion);
		draftKept = true;
	});
	$effect(() => {
		if (draftKept) keepDraft(draftPerson, draftVersion, draftText);
	});
	/** QA-6 and P-15: a phone-sized screen and a touch pointer (read in the browser). */
	let phone = $state(false);
	let coarse = $state(false);
	onMount(() => {
		const narrow = matchMedia('(max-width: 767px)');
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
	const authorLabel = (c: Comment) => ('author' in c ? c.author.name : c.author_name);
	const markable = $derived(kind === 'video' || kind === 'image');
	const writeAs = $derived<'draft' | 'studio' | 'log'>(data.side === 'client' ? 'draft' : logMode ? 'log' : 'studio');
	const gate = $derived(writeAs === 'log' ? store.log : store.composer);
	const canWrite = $derived(gate.allowed);
	const shownComments = $derived(shown ? (store.byItem(shown.id) as Comment[]) : []);
	const ticks = $derived(shownComments.map((c) => c.anchor.frame).filter((f): f is number => f != null));
	const selectedComment = $derived((store.comments as Comment[]).find((c) => c.id === store.selected) ?? null);
	const shownRange = $derived<[number, number] | null>(
		composing && composeRange
			? composeRange
			: selectedComment?.anchor.range && selectedComment.item_id === shown?.id
				? [selectedComment.anchor.range[0], selectedComment.anchor.range[1]]
				: null
	);
	const panelItems = $derived(items.map((i) => ({ id: i.id, name: i.slot_name, fps: i.file.fps ?? null })));
	// Slice B: what the send, approve and record dialogs list.
	const actionComments = $derived<ListedComment[]>(
		(store.comments as Comment[]).map((c) => ({
			id: c.id,
			label: `${c.number ? `#${c.number}` : data.side === 'studio' ? 'Logged' : 'Draft'} · ${authorName(c)}: ${c.body}`,
			item: c.slot_name
		}))
	);
	const actionItems = $derived<ListedItem[]>(items.map((i) => ({ id: i.id, name: i.slot_name })));
	const frameWhere = $derived(kind === 'video' ? `, frame ${frame + 1}` : '');

	// 3D pins (Slice C): the pin button, the badges, the studio look tools.
	let pinMode = $state(false);
	let pinButton: HTMLButtonElement | undefined = $state();
	const pinnable = $derived(
		kind === 'model' && !!manifest?.sources.some((s) => s.rendition === 'glb_web' && s.rendition_id)
	);
	const pinMarkers = $derived<PinMarker[]>(
		kind === 'model'
			? shownComments
					.filter((c) => c.anchor.kind === 'pin' && c.anchor.pin)
					.map((c) => ({
						id: c.id,
						number: c.number ?? null,
						pin: c.anchor.pin as unknown as PinData,
						label: `${c.number != null ? `Comment #${c.number}` : 'Draft pin'} by ${authorLabel(c)}`
					}))
			: []
	);
	const selectedPin = $derived(
		store.selected && pinMarkers.some((m) => m.id === store.selected) ? store.selected : null
	);
	const studioTools = $derived(data.side === 'studio' && data.can.includes('version.upload'));

	function onpin(pin: PinData) {
		pinMode = false;
		startCompose({ kind: 'pin', pin } as unknown as AnchorBody, pinButton ?? { x: 24, y: 120 });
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

	function startCompose(anchor: AnchorBody, at: { x: number; y: number } | HTMLElement) {
		composeError = '';
		composeRange = null;
		pending = { anchor, at };
		composing = true;
	}

	function onplace(m: PlacedMark, at: { x: number; y: number }) {
		startCompose({ ...m, frame: kind === 'video' ? frame : null }, at);
	}

	function commentWhole(e: MouseEvent) {
		startCompose({ kind: 'whole', frame: kind === 'video' ? frame : null }, e.currentTarget as HTMLElement);
	}

	async function save(body: string) {
		if (reopening) return saveReopen(body);
		if (!pending || !shown) return;
		const anchor: AnchorBody = { ...pending.anchor };
		if (kind === 'video') {
			const f = pending.anchor.frame ?? frame;
			anchor.frame = f;
			if (composeRange) anchor.range = [Math.min(composeRange[0], f), Math.max(composeRange[1], f)];
		}
		const result = await store.create(mutator, { item_id: shown.id, body, anchor }, writeAs === 'log');
		if (result.status === 'ok') {
			composing = false;
			pending = null;
			draftText = '';
			markMode = markModeAfterSave(markMode, coarse);
			const id = (result.data as { id?: string } | null)?.id;
			if (id) store.select(id);
		} else {
			composeError = messageOf(result);
		}
	}

	/** Hide the composer and keep what was typed (Escape, a click outside, another item). */
	function hide() {
		composing = false;
		pending = null;
		reopening = null;
	}

	/** Discard: close and forget the text. */
	function cancel() {
		hide();
		draftText = '';
	}

	// "Still needs work" on an addressed comment (D16): the composer opens with the old mark and
	// posts a draft that reopens the original at the next send.
	// Studio, Log mode (gate P-1): the client said "still needs work" outside the portal; the
	// composer opens on the old mark and logs a comment that reopens the original when recorded.
	let reopening = $state<{ id: string; item: string; log: boolean } | null>(null);
	async function reopenComment(id: string, log = false) {
		const old = (store.comments as Comment[]).find((c) => c.id === id);
		const item = old && items.find((i) => i.slot_name === old.slot_name);
		if (!old || !item) {
			composeError = 'That item is not part of this version, so it cannot be reopened here.';
			return;
		}
		const trigger = document.activeElement instanceof HTMLElement ? document.activeElement : null;
		if (item.file.id !== current) {
			select(item.file.id);
			await tick();
		}
		const a = old.anchor;
		const anchor: AnchorBody = { kind: a.kind, x: a.x, y: a.y, w: a.w, h: a.h, frame: a.frame, range: a.range, pin: a.pin };
		composeError = '';
		composeRange = null;
		reopening = { id, item: item.id, log };
		pending = { anchor, at: trigger ?? { x: 200, y: 200 } };
		composing = true;
	}

	async function saveReopen(body: string) {
		if (!pending || !reopening) return;
		const target = reopening;
		const project = encodeURIComponent(data.id);
		const result = await mutator.run(
			() =>
				target.log
					? sendJson(fetch, 'POST', `/api/projects/${project}/versions/${encodeURIComponent(data.version.id)}/logged-comments`, {
							item_id: target.item,
							body,
							anchor: pending!.anchor,
							reopens: target.id
						})
					: sendJson(fetch, 'POST', `/api/projects/${project}/comments/${encodeURIComponent(target.id)}/reopen`, {
							item_id: target.item,
							body,
							anchor: pending!.anchor
						}),
			{
				invalidate: false,
				done: target.log ? 'Logged. It reopens the change when you record the round.' : 'Draft saved. Only your team sees it.'
			}
		);
		if (result.status === 'ok') {
			composing = false;
			pending = null;
			reopening = null;
			await store.refresh();
		} else if (result.status === 'error') {
			composeError = messageOf(result);
		}
	}

	function onrangekey(which: 'in' | 'out') {
		if (!composing) return;
		const [a, b] = composeRange ?? [frame, frame];
		composeRange = which === 'in' ? [frame, Math.max(b, frame)] : [Math.min(a, frame), frame];
	}

	/** Show a comment: its item, then its frame. */
	function openComment(c: Comment) {
		const item = items.find((i) => i.id === c.item_id);
		if (!item) return;
		const here = item.file.id === current;
		if (!here) select(item.file.id);
		if (c.anchor.frame != null) {
			if (here && stageRef) stageRef.seek(c.anchor.frame);
			else pendingSeek = c.anchor.frame;
		}
	}

	// A seek waiting for the item's player (deep links, the list).
	$effect(() => {
		const n = pendingSeek;
		if (n == null || !stageRef || manifest?.file_id !== stageFile) return;
		pendingSeek = null;
		stageRef.seek(n);
	});

	// `?comment=<id>`: select it and show its frame, once.
	onMount(() => {
		const id = page.url.searchParams.get('comment');
		if (!id) return;
		const c = (store.comments as Comment[]).find((x) => x.id === id);
		if (!c) return;
		store.select(id);
		openComment(c);
	});

	// Another item closes a half-written comment and leaves marking.
	$effect(() => {
		void current;
		untrack(() => {
			if (composing) hide();
			markMode = 'off';
			pinMode = false;
		});
	});

	const closedWhy = $derived.by(() => {
		switch (gate.reason) {
			case 'project_archived':
				return 'This project is archived: comments can be read, not added.';
			case 'review_approved':
				return 'This review is approved: comments can be read, not added.';
			case 'not_current_review':
				return 'This is an earlier version.';
			case 'cannot_comment':
				return writeAs === 'log' ? '' : 'Your role can read comments but not add them.';
			default:
				return '';
		}
	});

	const composerLabel = $derived(
		writeAs === 'log' ? 'Log the client feedback' : writeAs === 'draft' ? 'New draft comment' : 'New studio comment'
	);
	const studioItem = $derived(studio && shown ? (shown as ItemStudio) : null);
	const status = $derived(studioItem ? fileStatus(studioItem.file) : null);
	const backHref = $derived(studio ? `/projects/${data.id}/versions` : `/projects/${data.id}`);
	const backLabel = $derived(studio ? 'All versions' : data.project.name);
</script>

<svelte:window
	onkeydown={(e) => {
		// P-15: Escape leaves mark mode (not while the composer or a dialog is open: they take their own Escape).
		if (leavesMarkMode(e.key, markMode, composing || !!document.querySelector('[role="dialog"]'))) markMode = 'off';
	}}
/>

<svelte:head>
	<title>{shortTitle} · {data.project.name} · Xperienz</title>
</svelte:head>

<div class="review" data-testid="review-page">
	<p><a class="back" href={backHref}>← {backLabel}</a></p>
	<div class="head">
		<h1 data-testid="review-title">{title}{data.version.label ? ` · ${data.version.label}` : ''}</h1>
		<p class="muted">
			{data.milestone ? `${milestoneName || data.milestone.name} · ${KIND_LABEL[data.milestone.kind as MilestoneKind]} · ` : ''}{data.project.name}
		</p>
	</div>

	{#if items.length === 0}
		<p class="card" data-testid="no-items">
			{#if data.side === 'studio' && 'visibility' in data.version && data.version.visibility === 'shared'}
				This version is shared but has no files, so the client sees it empty. If an Admin deleted this
				project's media, an Admin can restore it from the project page for 30 days; otherwise add
				files or take the version back.
			{:else}
				This version has no items yet.
			{/if}
		</p>
	{:else}
		<div class="layout">
			<div class="main">
				<section class="stage-area" aria-label="Viewer">
					{#if problem}
						<p class="card error-text" role="alert">{problem}</p>
					{:else if manifest && manifest.file_id === stageFile}
						<!-- slice C: stage: pins, pin mode and the studio look reach the 3D viewer -->
						<MediaStage
							pins={pinMarkers}
							pinMode={pinMode && !composing}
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
							{#snippet overlay(box: ContentBox)}
								<MarkerLayer
									comments={shownComments}
									{box}
									frame={kind === 'video' ? frame : null}
									selected={store.selected}
									onselect={(id) => store.select(id)}
								/>
								<AnnotationLayer
									mode={composing ? 'off' : markMode}
									{box}
									where={frameWhere}
									{onplace}
									oncancel={() => (markMode = 'off')}
								/>
							{/snippet}
						</MediaStage>
					{:else}
						<p class="loading muted" role="status">Loading {shown?.slot_name ?? 'the file'}…</p>
					{/if}
				</section>
				{#if compareWith}
					<CompareToggle bind:comparing otherLabel={compareWith.label} />
					{#if comparing && compareNote}<p class="muted small" role="status">{compareNote}</p>{/if}
				{/if}
				{#if canWrite && shown}
					<div class="comment-bar" data-testid="comment-bar">
						{#if markable}
							<button
								type="button"
								class="btn"
								aria-pressed={markMode !== 'off'}
								data-testid="mark-mode"
								onclick={() => (markMode = markMode === 'off' ? 'point' : 'off')}
							>
								{markMode === 'off' ? 'Mark on the picture' : 'Stop marking'}
							</button>
						{/if}
						{#if pinnable}
							<button
								type="button"
								class="btn"
								bind:this={pinButton}
								aria-pressed={pinMode}
								data-testid="pin-mode"
								onclick={() => (pinMode = !pinMode)}
							>
								{pinMode ? 'Stop pinning' : 'Pin on the model'}
							</button>
						{/if}
						<button type="button" class="btn secondary" data-testid="comment-whole" onclick={commentWhole}>
							{kind === 'video' ? 'Comment on this frame' : 'Comment on this item'}
						</button>
						{#if kind === 'video'}
							<span class="muted small" data-testid="exact-readout">{exact ? 'Exact frame' : 'Frame from the player'}</span>
						{/if}
					</div>
					{#if pinMode}
						<p class="muted small" role="status" data-testid="pin-hint">
							Click the spot on the model to pin your comment there. With the keyboard, focus the model and press Enter to pin the centre of the picture.
						</p>
					{/if}
					{#if markMode !== 'off'}
						<p class="muted small" role="status">
							Click the picture to place a point, or drag for a rectangle. With the keyboard, focus the picture and press Enter.
						</p>
					{/if}
				{/if}
				{#if items.length > 1}
					<Filmstrip items={filmstrip} {current} onselect={select} label="Items in {shortTitle}" />
				{/if}
			</div>

			<aside class="panel" aria-label="About this version">
				{#if switcher.length > 1}
					<nav class="switcher" aria-labelledby="switcher-title">
						<h2 id="switcher-title">Versions</h2>
						<ul>
							{#each switcher as s (s.id)}
								<li>
									<a href="/projects/{data.id}/versions/{s.id}" aria-current={s.id === data.version.id ? 'page' : undefined}>
										<span>{s.label}</span>
										{#if s.note}<span class="muted note">{s.note}</span>{/if}
									</a>
								</li>
							{/each}
						</ul>
					</nav>
				{/if}

				{#if shown}
					<section class="details" aria-labelledby="details-title" data-testid="file-details">
						<h2 id="details-title">{shown.slot_name}</h2>
						<dl>
							<div><dt>Kind</dt><dd>{KIND_NAME[shown.file.media_kind] ?? 'File'}</dd></div>
							{#if shown.file.width && shown.file.height}
								<div><dt>Size</dt><dd>{shown.file.width} × {shown.file.height}</dd></div>
							{/if}
							{#if shown.file.duration_ms}
								<div><dt>Length</dt><dd>{formatDuration(shown.file.duration_ms)}</dd></div>
							{/if}
							{#if shown.file.fps}
								<div><dt>Frame rate</dt><dd>{(shown.file.fps.num / shown.file.fps.den).toFixed(3).replace(/\.?0+$/, '')} fps</dd></div>
							{/if}
							{#if studioItem}
								<div><dt>File</dt><dd>{studioItem.file.original_name}</dd></div>
								<div><dt>File size</dt><dd>{formatBytes(studioItem.file.size_bytes)}</dd></div>
								{#if status}
									<div>
										<dt>Status</dt>
										<dd class="tone-{status.tone}"><span aria-hidden="true">{status.icon}</span> {status.label}{status.reason ? `: ${status.reason}` : ''}</dd>
									</div>
								{/if}
								{#if studioItem.carried_from_version_id}
									{@const from = (data.siblings as VersionStudio[]).find((v) => v.id === studioItem.carried_from_version_id)}
									<div><dt>Carried over</dt><dd>from {from ? studioTitle(from) : 'an earlier version'}</dd></div>
								{/if}
								{#if studioItem.file.flags.length > 0}
									<div>
										<dt>Notes</dt>
										<dd>
											{#each flagSentences(studioItem.file.flags) as sentence (sentence)}
												<p class="flag">{sentence}</p>
											{/each}
										</dd>
									</div>
								{/if}
							{/if}
						</dl>
					</section>
				{/if}

				{#if store.mayLog}
					<label class="log-toggle" data-testid="log-toggle">
						<input type="checkbox" bind:checked={logMode} />
						<span>Log client feedback</span>
					</label>
					{#if logMode}
						<p class="muted small">
							What you mark now is written down as the client's feedback ("Logged · not recorded yet"). Record it as a
							round when you have everything.
						</p>
					{/if}
				{/if}
				{#if closedWhy}
					<p class="closed" data-testid="composer-closed">
						{closedWhy}
						{#if gate.reason === 'not_current_review' && store.currentVersion}
							<a href="/projects/{data.id}/versions/{store.currentVersion.id}">Comment on Version {store.currentVersion.client_number}</a>
						{/if}
					</p>
				{/if}
				<section aria-labelledby="comments-title">
					<CommentPanel
						{store}
						side={data.side}
						items={panelItems}
						shownItem={shown?.id ?? null}
						onopen={openComment}
						onreopen={reopenComment}
						onlog={logMode && store.mayLog && store.log.allowed ? (id) => reopenComment(id, true) : undefined}
						versionId={data.version.id}
					/>
				</section>
			</aside>
		</div>

		{#snippet composer()}
			<Composer
				mode={writeAs}
				summary={markSummary({ ...pending!.anchor, range: composeRange, fps: shown?.file.fps ?? null })}
				video={kind === 'video'}
				{frame}
				bind:range={composeRange}
				busy={mutator.busy}
				error={composeError}
				initial={reopening ? '' : draftText}
				restored={!reopening && draftText !== ''}
				onbody={(t) => {
					if (!reopening) draftText = t;
				}}
				onsave={save}
				onhide={hide}
				oncancel={cancel}
			/>
		{/snippet}
		{#if pending && phone}
			<ComposerSheet label={composerLabel} at={pending.at} onclose={hide}>
				{@render composer()}
			</ComposerSheet>
		{:else if pending}
			<Popover
				bind:open={composing}
				label={composerLabel}
				anchor={pending.at}
				keepOpenWithin={kind === 'video' ? '[data-testid="video-player"]' : undefined}
				onOpenChange={(o) => {
					if (!o) pending = null;
				}}
			>
				{@render composer()}
			</Popover>
		{/if}

		<!-- slice B: actions -->
		<ReviewActions
			projectId={data.id}
			versionId={data.version.id}
			versionLabel={dialogLabel}
			{milestoneName}
			comments={actionComments}
			currentVersionId={store.currentVersion?.id ?? null}
			items={actionItems}
			canDecideExtra={data.can.includes('extra_round.decide')}
			{recordMin}
			onrequests={(rs) => (waitingRounds = new Set(rs.map((r) => r.round_id).filter((x): x is string => !!x)))}
			onchanged={() => store.refresh()}
		/>
		<!-- /slice B: actions -->

		{#if items.length > 1}
			<nav class="bottom-bar" aria-label="Move between items" data-testid="bottom-bar" data-bottom-bar>
				<button type="button" class="btn secondary" aria-disabled={index === 0 ? 'true' : undefined} onclick={() => step(-1)}>
					<span aria-hidden="true">←</span> Previous<span class="sr-only"> item</span>
				</button>
				<span class="count">{index + 1} of {items.length}</span>
				<button type="button" class="btn secondary" aria-disabled={index === items.length - 1 ? 'true' : undefined} onclick={() => step(1)}>
					Next<span class="sr-only"> item</span> <span aria-hidden="true">→</span>
				</button>
			</nav>
		{/if}
	{/if}
</div>

<style>
	.back {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
		color: var(--text-strong);
	}
	.head h1 {
		margin-bottom: var(--space-1);
	}
	.head p {
		margin: 0 0 var(--space-4);
	}
	.layout {
		display: grid;
		grid-template-columns: minmax(0, 7fr) minmax(16rem, 3fr);
		gap: var(--space-5);
		align-items: start;
	}
	.main {
		display: grid;
		/* One column that may shrink below the player's content width (no sideways scroll at 375 px). */
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.loading {
		min-height: 16rem;
		display: flex;
		align-items: center;
		justify-content: center;
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		margin: 0;
	}
	.panel {
		display: grid;
		gap: var(--space-5);
	}
	.panel h2 {
		font-size: 17px;
		margin-bottom: var(--space-2);
	}
	.switcher ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-1);
	}
	.switcher a {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: var(--space-2);
		align-items: center;
		min-height: 44px;
		padding: var(--space-2) var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		color: var(--text);
		text-decoration: none;
	}
	.switcher a[aria-current='page'] {
		border-color: var(--text-strong);
		color: var(--text-strong);
		font-weight: 600;
	}
	.switcher a[aria-current='page']::before {
		content: '▸ ';
	}
	.switcher a:hover {
		background: var(--surface-2);
	}
	.note {
		font-weight: 400;
		font-size: 13px;
	}
	dl {
		margin: 0;
		display: grid;
		gap: var(--space-2);
	}
	dl div {
		display: grid;
		grid-template-columns: 7rem minmax(0, 1fr);
		gap: var(--space-2);
	}
	dt {
		color: var(--text-2);
	}
	dd {
		margin: 0;
	}
	.flag {
		margin: 0 0 var(--space-1);
	}
	.tone-ok {
		color: var(--success);
	}
	.tone-busy {
		color: var(--warning);
	}
	.tone-bad {
		color: var(--danger);
	}
	.comment-bar {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.comment-bar .btn {
		min-height: 44px;
	}
	.small {
		margin: 0;
		font-size: 13px;
	}
	.log-toggle {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 44px;
		font-weight: 600;
	}
	.log-toggle input {
		width: 22px;
		height: 22px;
	}
	.closed {
		margin: 0;
		padding: var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
	}
	.bottom-bar {
		display: none;
	}
	@media (max-width: 767px) {
		.layout {
			grid-template-columns: minmax(0, 1fr);
			gap: var(--space-4);
		}
		.review :global(.stage) {
			--stage-height: min(60vh, 28rem);
		}
		/* Room for the fixed bar, so it never covers the last details. */
		.review:has(.bottom-bar) {
			padding-bottom: calc(76px + env(safe-area-inset-bottom));
		}
		.bottom-bar {
			display: flex;
			align-items: center;
			justify-content: space-between;
			gap: var(--space-3);
			position: fixed;
			left: 0;
			right: 0;
			bottom: 0;
			z-index: 50;
			padding: var(--space-2) var(--space-4) calc(var(--space-2) + env(safe-area-inset-bottom));
			background: var(--surface-1);
			border-top: 1px solid var(--border);
		}
		.bottom-bar .btn {
			min-height: 48px;
			min-width: 7.5rem;
		}
		.count {
			color: var(--text-strong);
			font-variant-numeric: tabular-nums;
		}
	}
</style>
