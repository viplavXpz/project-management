<script lang="ts">
	import type { Span } from '$lib/help/markdown';

	let { data } = $props();
</script>

<svelte:head><title>Correcting a recorded decision · Xperienz</title></svelte:head>

{#snippet line(parts: Span[])}
	{#each parts as s, i (i)}{#if s.kind === 'strong'}<strong>{s.text}</strong>{:else if s.kind === 'code'}<code
				>{s.text}</code
			>{:else}{s.text}{/if}{/each}
{/snippet}

<article class="doc" data-testid="help-correcting">
	{#if data.canAudit}
		<p class="back"><a href="/admin/audit?recorded=1">Back to the audit log</a></p>
	{/if}
	{#each data.blocks as b, i (i)}
		{#if b.kind === 'heading'}
			{#if b.level === 1}<h1>{@render line(b.spans)}</h1>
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
	.back {
		margin: 0 0 var(--space-3);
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
