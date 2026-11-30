<!--
	The review page of one version. Desktop: the stage (about 70 %) with the filmstrip under it,
	and a panel with the version switcher and the shown file's details; the studio also sees where
	comments will go (Plan 4). Phone: the stage on top, the filmstrip as a row, the player's
	frame-step buttons, and a fixed bottom bar to move between items. Clients see their own
	numbering ("Version 1"), item names only, never file names or people.
-->
<script lang="ts">
	import { untrack } from 'svelte';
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
						<MediaStage {manifest} refresh={() => handle?.refresh() ?? Promise.resolve()} label={shown?.slot_name ?? 'Media'} bind:frame />
					{:else}
						<p class="loading muted" role="status">Loading {shown?.slot_name ?? 'the file'}…</p>
					{/if}
				</section>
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

				{#if studio}
					<section class="comments-soon" aria-labelledby="comments-title" data-testid="comments-placeholder">
						<h2 id="comments-title">Comments</h2>
						<p class="muted">Comments arrive soon: frame and point comments, and review rounds, come in the next update.</p>
					</section>
				{:else}
					<!-- P-6: until comments arrive, say how feedback reaches the studio. -->
					<section class="comments-soon" aria-labelledby="feedback-title" data-testid="feedback-for-now">
						<h2 id="feedback-title">Feedback</h2>
						<p class="muted">
							Comments on the picture arrive soon. For now, send your feedback to your contact at the studio, by email or
							message, naming the item and the time or frame.
						</p>
					</section>
				{/if}
			</aside>
		</div>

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
	.comments-soon {
		padding: var(--space-4);
		border: 1px dashed var(--border);
		border-radius: var(--radius-input);
	}
	.comments-soon p {
		margin: 0;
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
