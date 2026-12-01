<!--
	A comment's snapshot for the studio's lists (D30): the exact video frame, the still, or the 3D
	view from the pin's camera, made by the worker after the send. Studio only: the endpoint
	answers 404 to everyone else, and this component is only drawn in the studio block of a card.
	Until the worker has made it (or when it never could) the card shows what the file already
	has: its thumbnail or poster, or just the kind's icon.

	Reads the project and the item's name from the review page it sits on, so the card needs one
	line: `<SnapshotThumb comment={c} />`.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { api } from '$lib/api/client';
	import { fetchManifest } from '$lib/media/manifest';
	import { timecode } from '$lib/media/frames';
	import type { Comment } from './types';
	import { hasSnapshot } from './review-rules';

	let { comment }: { comment: Comment } = $props();

	let src = $state<string | null>(null);
	let fallback = $state(false);

	const project = $derived(page.params.id ?? '');
	const item = $derived(
		(page.data.version?.items as { id: string; slot_name: string; file: { id: string; media_kind: string } }[] | undefined)?.find(
			(i) => i.id === comment.item_id
		) ?? null
	);
	const name = $derived(item?.slot_name ?? 'this item');
	const alt = $derived.by(() => {
		const a = comment.anchor;
		if (a.kind === 'pin' || item?.file.media_kind === 'model') return `View of #${comment.number} on ${name}`;
		if (a.frame != null) {
			const tc = a.fps ? ` (${timecode(a.frame, a.fps)})` : '';
			return `Frame ${a.frame + 1} of ${name}${tc}`;
		}
		return `${name}, as commented on #${comment.number}`;
	});

	onMount(() => {
		let cancelled = false;
		(async () => {
			// QA-7: ask for the snapshot only when there is one (no 404 in the console for the rest).
			if (hasSnapshot(comment)) {
				try {
					const res = await api(fetch, `/api/projects/${encodeURIComponent(project)}/comments/${encodeURIComponent(comment.id)}/snapshot`);
					if (res.ok) {
						const body = (await res.json()) as { url: string };
						if (!cancelled) src = body.url;
						return;
					}
				} catch {
					// Fall through to the file's own picture.
				}
			}
			if (cancelled || !item) return;
			try {
				const m = await fetchManifest(fetch, project, item.file.id);
				const url = m.sources.find((s) => s.rendition === 'image_thumb')?.url ?? m.poster?.url ?? null;
				if (!cancelled) {
					src = url;
					fallback = true;
				}
			} catch {
				// The kind's icon stays.
			}
		})();
		return () => {
			cancelled = true;
		};
	});
</script>

<div class="thumb" data-testid="snapshot-thumb" data-fallback={fallback ? 'true' : 'false'}>
	{#if src}
		<img {src} alt={fallback ? `${name} (preview)` : alt} loading="lazy" onerror={() => (src = null)} />
	{:else}
		<span class="none" aria-hidden="true">{item?.file.media_kind === 'model' ? '3D' : '▢'}</span>
	{/if}
</div>

<style>
	.thumb {
		width: 160px;
		max-width: 100%;
		aspect-ratio: 16 / 9;
		display: flex;
		align-items: center;
		justify-content: center;
		overflow: hidden;
		border-radius: var(--radius-input);
		background: var(--surface-2, #1b1b1b);
		color: var(--text-2);
	}
	img {
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
</style>
