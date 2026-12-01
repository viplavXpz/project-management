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
	import { onMount, untrack } from 'svelte';
	import { provideMutator, messageOf } from '$lib/ui/mutate.svelte';
	import Popover from '$lib/ui/Popover.svelte';
	import AnnotationLayer, { type PlacedMark } from '$lib/review/AnnotationLayer.svelte';
	import MarkerLayer from '$lib/review/MarkerLayer.svelte';
	import CommentPanel from '$lib/review/CommentPanel.svelte';
	import Composer from '$lib/review/Composer.svelte';
	import { createCommentStore } from '$lib/review/store.svelte';
	import ReviewActions from '$lib/review/ReviewActions.svelte';
	import type { ListedComment, ListedItem } from '$lib/review/dialogs';
	import { markSummary } from '$lib/review/vocabulary';
	import { authorName, type AnchorBody, type Comment } from '$lib/review/types';
	import type { LookSetting, PinData, PinMarker } from '$lib/review/pins';
	import { sendJson } from '$lib/api/client';
	import type { ContentBox } from '$lib/review/anchors';
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { flagSentences } from '$lib/admin/errors';
	import Filmstrip, { type FilmstripItem } from '$lib/media/Filmstrip.svelte';
	import MediaStage from '$lib/media/MediaStage.svelte';
	import { formatBytes, formatDuration } from '$lib/media/format';
	import { ManifestError, fetchManifest, loadManifest, type ManifestHandle } from '$lib/media/manifest';
	import type { ItemClient, ItemStudio, MediaManifest, VersionClient, VersionStudio } from '$lib/media/types';
	import { KIND_LABEL } from '$lib/format';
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
		const file = current;
		if (!file) return;
		let cancelled = false;
		problem = '';
		frame = 0;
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

	const store = $derived.by(() =>
		createCommentStore({
			project: data.id,
			version: data.version.id,
			side: data.side,
			fetch,
			initial: untrack(() => data.comments)
		})
	);
	$effect(() => store.start());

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
			label: `${c.number ? `#${c.number}` : 'Draft'} · ${authorName(c)}: ${c.body}`,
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
			const id = (result.data as { id?: string } | null)?.id;
			if (id) store.select(id);
		} else {
			composeError = messageOf(result);
		}
	}

	function cancel() {
		composing = false;
		pending = null;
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
		if (n == null || !stageRef || manifest?.file_id !== current) return;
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
			if (composing) cancel();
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

	const studioItem = $derived(studio && shown ? (shown as ItemStudio) : null);
	const status = $derived(studioItem ? fileStatus(studioItem.file) : null);
	const backHref = $derived(studio ? `/projects/${data.id}/versions` : `/projects/${data.id}`);
	const backLabel = $derived(studio ? 'All versions' : data.project.name);
</script>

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
		<p class="card">This version has no items yet.</p>
	{:else}
		<div class="layout">
			<div class="main">
				<section class="stage-area" aria-label="Viewer">
					{#if problem}
						<p class="card error-text" role="alert">{problem}</p>
					{:else if manifest && manifest.file_id === current}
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
					<CommentPanel {store} side={data.side} items={panelItems} shownItem={shown?.id ?? null} onopen={openComment} />
				</section>
			</aside>
		</div>

		{#if pending}
			<Popover
				bind:open={composing}
				label={writeAs === 'log' ? 'Log the client feedback' : writeAs === 'draft' ? 'New draft comment' : 'New studio comment'}
				anchor={pending.at}
				onOpenChange={(o) => {
					if (!o) pending = null;
				}}
			>
				<Composer
					mode={writeAs}
					summary={markSummary({ ...pending.anchor, range: composeRange, fps: shown?.file.fps ?? null })}
					video={kind === 'video'}
					{frame}
					bind:range={composeRange}
					busy={mutator.busy}
					error={composeError}
					onsave={save}
					oncancel={cancel}
				/>
			</Popover>
		{/if}

		<!-- slice B: actions -->
		<ReviewActions
			projectId={data.id}
			versionId={data.version.id}
			versionLabel={shortTitle}
			{milestoneName}
			comments={actionComments}
			items={actionItems}
			canDecideExtra={data.can.includes('extra_round.decide')}
			onchanged={() => store.refresh()}
		/>
		<!-- /slice B: actions -->

		{#if items.length > 1}
			<nav class="bottom-bar" aria-label="Move between items" data-testid="bottom-bar">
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
		color: var(--accent);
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
		font-size: 1.05rem;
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
		border-color: var(--accent);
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
		font-size: 0.85rem;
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
		font-size: 0.85rem;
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
