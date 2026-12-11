<!--
	Test harness for the players (Task 17's browser tests; 404 unless PUBLIC_TEST_HARNESS=1).
	`?project=<id>&files=<id>,<id>…&names=<slot>|<slot>…` shows the files in a filmstrip with the
	first one on stage, each manifest kept fresh by `loadManifest`.
-->
<script lang="ts">
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { page } from '$app/state';
	import Filmstrip, { type FilmstripItem } from '$lib/media/Filmstrip.svelte';
	import MediaStage from '$lib/media/MediaStage.svelte';
	import { fetchManifest, loadManifest, type ManifestHandle } from '$lib/media/manifest';
	import type { MediaManifest } from '$lib/media/types';

	const project = $derived(page.url.searchParams.get('project') ?? '');
	const files = $derived((page.url.searchParams.get('files') ?? '').split(',').filter(Boolean));
	const names = $derived((page.url.searchParams.get('names') ?? '').split('|'));

	let items = $state<FilmstripItem[]>([]);
	let current = $state<string | undefined>();
	let manifest = $state<MediaManifest | null>(null);
	let problem = $state('');
	let frame = $state(0);
	let handle: ManifestHandle | null = null;

	// The filmstrip: every file's kind and thumbnail.
	$effect(() => {
		const p = project;
		const ids = files;
		let cancelled = false;
		void Promise.all(ids.map((f) => fetchManifest(fetch, p, f)))
			.then((ms) => {
				if (cancelled) return;
				items = ms.map((m, i) => ({
					id: m.file_id,
					name: names[i] || `File ${i + 1}`,
					kind: m.media_kind,
					thumb: m.sources.find((s) => s.rendition === 'image_thumb')?.url ?? m.poster?.url ?? null
				}));
				current ??= ids[0];
			})
			.catch((e) => (problem = String(e)));
		return () => {
			cancelled = true;
		};
	});

	// The shown file's manifest, refreshed before its URLs expire.
	$effect(() => {
		const p = project;
		const f = current;
		if (!f) return;
		let cancelled = false;
		frame = 0;
		void loadManifest(fetch, p, f, { onChange: (m) => (manifest = m) })
			.then((h) => {
				if (cancelled) return h.dispose();
				handle = h;
				manifest = h.current;
			})
			.catch((e) => (problem = String(e)));
		return () => {
			cancelled = true;
			handle?.dispose();
			handle = null;
		};
	});

	const currentName = $derived(items.find((i) => i.id === current)?.name ?? 'Media');
</script>

<svelte:head><title>Media harness</title></svelte:head>

<PageHeader title="Media harness" />
{#if problem}
	<p class="error-text" role="alert">{problem}</p>
{/if}
<div class="layout">
	{#if items.length > 1}
		<Filmstrip {items} bind:current />
	{/if}
	<section class="main" aria-label="Viewer">
		{#if manifest && manifest.file_id === current}
			<MediaStage {manifest} refresh={() => handle?.refresh() ?? Promise.resolve()} label={currentName} bind:frame />
			<p class="muted" data-testid="harness-frame">Bound frame: {frame}</p>
		{:else}
			<p class="muted">Loading…</p>
		{/if}
	</section>
</div>

<style>
	.layout {
		display: grid;
		grid-template-columns: 16rem minmax(0, 1fr);
		gap: var(--space-4);
		align-items: start;
	}
	.layout:has(> .main:only-child) {
		grid-template-columns: minmax(0, 1fr);
	}
	@media (max-width: 767px) {
		.layout {
			grid-template-columns: minmax(0, 1fr);
		}
	}
</style>
