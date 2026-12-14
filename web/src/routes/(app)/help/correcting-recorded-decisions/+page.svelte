<script lang="ts">
	import type { Span } from '$lib/help/markdown';
	import PageHeader from '$lib/ui/PageHeader.svelte';

	let { data } = $props();

	const first = $derived(data.blocks.find((b) => b.kind === 'heading' && b.level === 1));
	const title = $derived(first && first.kind === 'heading' ? first.spans.map((s) => s.text).join('') : 'Correcting a recorded decision');
</script>

<svelte:head><title>Correcting a recorded decision · Xperienz</title></svelte:head>

{#snippet line(parts: Span[])}
	{#each parts as s, i (i)}{#if s.kind === 'strong'}<strong>{s.text}</strong>{:else if s.kind === 'code'}<code
				>{s.text}</code
			>{:else}{s.text}{/if}{/each}
{/snippet}

<article class="doc" data-testid="help-correcting">
	<PageHeader {title} parent={data.canAudit ? { label: 'the audit log', href: '/settings/audit?recorded=1' } : { label: 'Help', href: '/help' }} />
	{#each data.blocks as b, i (i)}
		{#if b.kind === 'heading'}
			{#if b.level === 1}
				<!-- The page's heading is the PageHeader above. -->
			{:else if b.level === 2}<h2>{@render line(b.spans)}</h2>
			{:else}<h3>{@render line(b.spans)}</h3>{/if}
		{:else if b.kind === 'paragraph'}
			<p>{@render line(b.spans)}</p>
		{:else if b.ordered}
			<ol>
				{#each b.items as item, j (j)}<li>{@render line(item)}</li>{/each}
			</ol>
		{:else}
			<ul>
				{#each b.items as item, j (j)}<li>{@render line(item)}</li>{/each}
			</ul>
		{/if}
	{/each}
</article>

<style>
	.doc {
		max-width: 46rem;
		line-height: 1.55;
	}
	h2 {
		margin-top: var(--space-5, 2rem);
	}
	li + li {
		margin-top: var(--space-1);
	}
	code {
		background: var(--surface-2);
		padding: 0 var(--space-1);
		border-radius: 4px;
	}
</style>
