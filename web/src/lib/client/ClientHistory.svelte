<script lang="ts">
	/** The client's history: one dated list, newest first. The page holds the loading and the deep
	 *  links (`#entry-{id}`); this draws it. */
	import { historyLine } from '$lib/project/history';
	import { rowDay } from '$lib/format';
	import type { ClientHead } from '$lib/project/head';
	import type { HistoryEntryClient } from '$lib/project/types';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import ProjectTabs from '$lib/project/ProjectTabs.svelte';
	import { monthOf } from './words';

	let { id, name, head, entries, more, loading, failed, missing, searching, onolder, notice = $bindable() }: {
		id: string;
		name: string;
		head: ClientHead;
		entries: HistoryEntryClient[];
		more: boolean;
		loading: boolean;
		failed: boolean;
		/** The linked entry is gone. */
		missing: boolean;
		searching: boolean;
		onolder: () => void;
		notice?: HTMLElement;
	} = $props();

	/** Newest first, in groups by month. */
	const months = $derived.by(() => {
		const out: { month: string; entries: HistoryEntryClient[] }[] = [];
		for (const e of entries) {
			const month = monthOf(e.happened_on);
			const last = out[out.length - 1];
			if (last && last.month === month) last.entries.push(e);
			else out.push({ month, entries: [e] });
		}
		return out;
	});
</script>

<div class="page">
	<PageHeader title={head.title} parent={head.parent} meta={head.meta} />
	<ProjectTabs id={id} side="client" />
	<h2 class="title">What was agreed</h2>
	<p class="intro">Every date you confirmed and every version you approved, newest first. A date the studio has asked to change, and you have not answered yet, is on Overview.</p>
	{#if missing}
		<p role="status" tabindex="-1" bind:this={notice} data-testid="entry-missing">This entry is no longer available.</p>
	{:else if searching}
		<p role="status" data-testid="entry-searching">Looking for that entry</p>
	{/if}
	{#if entries.length === 0}
		<EmptyState line="Nothing has been agreed yet." />
	{:else}
		<!-- svelte-ignore a11y_no_redundant_roles -->
		<ol role="list" class="history" aria-label="History">
			{#each months as g (g.month)}
				{#each g.entries as e, i (e.id)}
					{@const l = historyLine(e, 'client')}
					<li id="entry-{e.id}" class:first={i === 0}>
						{#if i === 0}<h3 class="month">{g.month}</h3>{/if}
						<time datetime={e.happened_on}>{rowDay(e.happened_on)}</time>
						<div>
							<p class="line">{l.text}</p>
							{#if l.detail}<p class="detail">{l.detail}</p>{/if}
						</div>
					</li>
				{/each}
			{/each}
		</ol>
	{/if}
	{#if more}
		<button type="button" class="btn quiet" disabled={loading} onclick={onolder}>{loading ? 'Loading' : 'Show older'}</button>
	{/if}
	{#if failed}<p class="error-text" role="alert">Older entries did not load. Check your connection and try again.</p>{/if}
</div>

<style>
	.page {
		max-width: 720px;
		margin: 0 auto;
	}
	p {
		margin: 0;
	}
	.title {
		margin: 0 0 var(--space-1);
		font: var(--t-head);
		color: var(--text-strong);
	}
	.intro {
		margin-bottom: var(--space-4);
		color: var(--text);
	}
	.month {
		grid-column: 1 / -1;
		margin: 0 0 var(--space-2);
		font: var(--t-label);
		color: var(--text-2);
	}
	li.first:not(:first-child) {
		margin-top: var(--space-4);
	}
	ol {
		list-style: none;
		margin: 0 0 var(--space-3);
		padding: 0;
		border-top: 1px solid var(--border);
	}
	li {
		display: grid;
		grid-template-columns: 8rem minmax(0, 1fr);
		gap: 0 var(--space-4);
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
		scroll-margin-top: calc(var(--top) + var(--space-4));
	}
	time {
		color: var(--text-2);
		font-variant-numeric: tabular-nums;
	}
	.line {
		color: var(--text-strong);
	}
	.detail {
		white-space: pre-line;
	}
	@media (max-width: 767px) {
		li {
			grid-template-columns: minmax(0, 1fr);
		}
	}
</style>
