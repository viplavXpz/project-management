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
</script>

<div class="page">
	<PageHeader title={head.title} parent={head.parent} meta={head.meta} />
	<ProjectTabs id={id} side="client" />
	<h2 class="sr-only">History</h2>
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
			{#each entries as e (e.id)}
				{@const l = historyLine(e, 'client')}
				<li id="entry-{e.id}">
					<time datetime={e.happened_on}>{rowDay(e.happened_on)}</time>
					<div>
						<p class="line">{l.text}</p>
						{#if l.detail}<p class="detail">{l.detail}</p>{/if}
					</div>
				</li>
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
	ol {
		list-style: none;
		margin: 0 0 var(--space-5);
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
