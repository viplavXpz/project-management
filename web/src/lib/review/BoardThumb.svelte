<!--
	The picture of one comment on the studio board (Plan 4 Slice E): its snapshot when the worker
	has made one (`GET …/comments/{cid}/snapshot` answers a signed URL, studio only), fetched
	only once the row is on screen. Without a snapshot (the worker is behind, the file is a model,
	or the request fails) a plain placeholder says what the comment is about, so a row is never
	empty or broken.
-->
<script lang="ts">
	import { api } from '$lib/api/client';

	let {
		projectId,
		commentId,
		hasSnapshot,
		alt
	}: {
		projectId: string;
		commentId: string;
		hasSnapshot: boolean;
		/** "Frame 120 of Hero 16:9". */
		alt: string;
	} = $props();

	let box: HTMLElement | undefined = $state();
	let url = $state<string | null>(null);
	let failed = $state(false);
	/** No picture will come: the tile says so and stays small. */
	const none = $derived(!hasSnapshot || failed);

	$effect(() => {
		if (!hasSnapshot || !box || url || typeof IntersectionObserver === 'undefined') return;
		const node = box;
		const seen = new IntersectionObserver((entries) => {
			if (!entries.some((e) => e.isIntersecting)) return;
			seen.disconnect();
			void load();
		});
		seen.observe(node);
		return () => seen.disconnect();
	});

	async function load() {
		try {
			const res = await api(
				fetch,
				`/api/projects/${encodeURIComponent(projectId)}/comments/${encodeURIComponent(commentId)}/snapshot`
			);
			if (!res.ok) {
				failed = true;
				return;
			}
			url = ((await res.json()) as { url: string }).url;
		} catch {
			failed = true;
		}
	}
</script>

<span class="thumb" bind:this={box} data-testid="board-thumb" data-empty={none ? '' : undefined}>
	{#if url && !failed}
		<img src={url} {alt} loading="lazy" onerror={() => (failed = true)} />
	{:else}
		<span class="placeholder" role="img" aria-label={alt} data-testid="thumb-fallback">
			<!-- Words, not a symbol: an empty box with a mark looked like a broken picture (UI audit 23 Dec, 33). -->
			{#if none}<span aria-hidden="true">No preview</span>{/if}
		</span>
	{/if}
</span>

<style>
	.thumb {
		display: inline-block;
		width: 96px;
		height: 54px;
		border-radius: var(--radius-input);
		overflow: hidden;
		background: var(--surface-2, var(--surface-1));
		border: 1px solid var(--border);
	}
	img {
		display: block;
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
	.placeholder {
		display: grid;
		place-items: center;
		width: 100%;
		height: 100%;
		padding: 0 var(--space-1);
		color: var(--text-2);
		font: var(--t-label);
		font-weight: 400;
		text-align: center;
	}
</style>
