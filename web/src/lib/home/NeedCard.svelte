<script lang="ts">
	/** One thing waiting on the client: the project, the line, and one big button (Plan 6 D5, D6). */
	import { cannotFinishLine, draftsLine, needButton, needHref, needLine, openContext } from './needs';
	import type { NeedItem } from './types';

	let { item, today, muted = false }: { item: NeedItem; today: string; muted?: boolean } = $props();
	const drafts = $derived(draftsLine(item));
	const href = $derived(needHref(item));
</script>

<li class="need card" class:muted data-testid="need" data-key={item.key}>
	<p class="project">{item.project_name}</p>
	<p class="line">{needLine(item, today)}</p>
	{#if drafts}<p class="muted">{drafts}</p>{/if}
	{#if muted}
		<p class="muted">{cannotFinishLine(item)}</p>
		{#if href}<a class="open" {href}>Open<span class="sr-only"> {openContext(item, today)}</span></a>{/if}
	{:else}
		{#if href}<a class="btn big" {href}>{needButton(item)}</a>{/if}
		{#if !item.can_finish}<p class="muted">{cannotFinishLine(item)}</p>{/if}
	{/if}
</li>

<style>
	.need {
		display: grid;
		gap: var(--space-2);
		padding: var(--space-4);
		list-style: none;
	}
	p {
		margin: 0;
	}
	.project {
		font-size: 0.85rem;
		font-weight: 600;
		color: var(--text-2);
	}
	.line {
		font-size: 1.05rem;
		color: var(--text-strong);
		overflow-wrap: anywhere;
	}
	.big {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		min-height: 52px;
		text-align: center;
		text-decoration: none;
	}
	.open {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
	}
</style>
