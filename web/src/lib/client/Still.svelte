<script lang="ts">
	/**
	 * A large still of the latest version the client has, at the top of their project. It asks for
	 * nothing the review page would not give this person: the version, then the file's signed
	 * manifest (both answer 404 to anyone else), and it carries the same watermark. Anything
	 * missing (still being prepared, no access, offline) shows nothing at all.
	 */
	import { onMount } from 'svelte';
	import { api } from '$lib/api/client';
	import { fetchManifest } from '$lib/media/manifest';
	import type { MediaManifest, VersionClient } from '$lib/media/types';
	import Watermark from '$lib/media/Watermark.svelte';

	let { id, versionId, name }: { id: string; versionId: string; name: string } = $props();

	let manifest = $state<MediaManifest | null>(null);
	const src = $derived(
		manifest &&
			(manifest.sources.find((s) => s.rendition === 'image_review')?.url ??
				manifest.poster?.url ??
				manifest.sources.find((s) => s.rendition === 'image_thumb')?.url ??
				null)
	);
	/** Its place is kept while it loads, so nothing jumps under a finger. */
	let none = $state(false);

	onMount(() => {
		let gone = false;
		void (async () => {
			try {
				const res = await api(fetch, `/api/projects/${encodeURIComponent(id)}/versions/${encodeURIComponent(versionId)}`);
				if (!res.ok) throw new Error(String(res.status));
				const version = (await res.json()) as VersionClient;
				const first = version.items[0];
				if (!first) throw new Error('empty');
				const m = await fetchManifest(fetch, id, first.file.id);
				if (gone) return;
				manifest = m;
				none = !src;
			} catch {
				// No still: the page is complete without it.
				if (!gone) none = true;
			}
		})();
		return () => (gone = true);
	});
</script>

{#if src && manifest && !none}
	<div class="still">
		<img {src} alt="" onerror={() => (none = true)} />
		<Watermark watermark={manifest.watermark} />
		<!-- Over the picture, not around it: the watermark's words are not the link's. -->
		<a href="/projects/{id}/versions/{versionId}" aria-label="Open {name}" data-testid="project-still"></a>
	</div>
{:else if !none}
	<div class="still" aria-hidden="true"></div>
{/if}

<style>
	.still {
		position: relative;
		display: block;
		overflow: hidden;
		aspect-ratio: 16 / 9;
		max-height: 360px;
		width: 100%;
		background: var(--stage);
		border-radius: var(--radius-card);
		margin: 0 0 var(--space-5);
	}
	a {
		position: absolute;
		inset: 0;
		z-index: 3;
		border-radius: inherit;
	}
	img {
		display: block;
		width: 100%;
		height: 100%;
		object-fit: contain;
	}
</style>
