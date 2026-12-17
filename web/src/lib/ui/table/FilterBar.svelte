<script lang="ts" generics="Row">
	/**
	 * The filters that are on, as chips under the toolbar, each removable, with "Clear filters" and
	 * the count ("312 of 4,712 people"). The count and "2 filters on" are announced politely
	 * whenever they change, so a filter that leaves people out is always said.
	 */
	import type { Snippet } from 'svelte';
	import Icon from '../Icon.svelte';
	import { CLOSE } from '../icons';
	import type { ColumnDef } from './columns';
	import { countWords } from './rows.svelte';
	import { type ViewFilter, type ViewSort, describeFilter, describeSort, filtersOn } from './view';

	let { filters, columns, sort = null, onsort, viewbar, matching, total, loaded = 0, complete = false, noun = 'people', singular = noun, loading = false, onremove, onedit, onclear }: {
		filters: ViewFilter[];
		columns: ColumnDef<Row>[];
		/** The sort that is on: shown as a chip, "Sorted by Follow-up, earliest first", with its own X. */
		sort?: ViewSort | null;
		/** The sort chip was pressed (flip the way) or its X (`null`: no sort). */
		onsort?: (next: 'flip' | null) => void;
		/** "Save changes / Discard" of a changed view, at the right of the chips. */
		viewbar?: Snippet;
		/** Rows after the filters; null until the first page answers. */
		matching: number | null;
		total: number | null;
		/** Rows loaded, and whether that is every row (an older server sends no totals). */
		loaded?: number;
		complete?: boolean;
		noun?: string;
		singular?: string;
		loading?: boolean;
		onremove: (index: number) => void;
		onedit: (index: number) => void;
		onclear: () => void;
	} = $props();

	const count = $derived(countWords({ total, matching, loaded, complete, filtered: filters.length > 0 }, noun, singular));
	// Said once the rows have answered, not while they are still being read.
	const said = $derived(loading || !count ? '' : filters.length ? `${filtersOn(filters.length)}. ${count}.` : `${count}.`);
</script>

{#if filters.length || sort || viewbar}
<div class="bar">
		{#if sort && onsort}
			{@const sortText = describeSort(sort, columns)}
			<ul class="chips" aria-label="Sort that is on">
				<li class="chip" data-testid="sort-chip">
					<button type="button" class="edit" onclick={() => onsort('flip')} aria-label={`${sortText}. Press to turn it round`}>{sortText}</button>
					<button type="button" class="x" onclick={() => onsort(null)} aria-label={`Remove the sort: ${sortText}`} data-testid="sort-remove"><Icon path={CLOSE} size={16} /></button>
				</li>
			</ul>
		{/if}
		{#if filters.length}
		<ul class="chips" aria-label="Filters that are on">
			{#each filters as f, i (i + describeFilter(f, columns))}
				{@const text = describeFilter(f, columns)}
				<li class="chip">
					<button type="button" class="edit" onclick={() => onedit(i)} aria-label={`Change filter: ${text}`}>{text}</button>
					<button type="button" class="x" onclick={() => onremove(i)} aria-label={`Remove filter: ${text}`} data-testid="filter-remove"><Icon path={CLOSE} size={16} /></button>
				</li>
			{/each}
		</ul>
		<button type="button" class="btn text" onclick={onclear} data-testid="filters-clear">Clear filters</button>
		<p class="count" data-testid="table-count">{count}</p>
		{/if}
		{#if viewbar}<div class="viewbar" class:alone={!filters.length}>{@render viewbar()}</div>{/if}
</div>
{/if}
	<p class="sr-only" role="status" aria-live="polite" aria-atomic="true" data-testid="table-announce">{said}</p>

<style>
	.bar {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
	}
	.chips {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.chip {
		display: inline-flex;
		align-items: center;
		/* The control scale (17 Dec): 36 px, 44 px on touch (was a fixed 32 px). */
		min-height: var(--hit);
		border: 1px solid var(--control-line);
		border-radius: var(--radius-round);
		background: var(--surface-2);
		font: var(--t-label);
		color: var(--text-strong);
	}
	.chip button {
		/* Inside the chip's 1 px border: the chip itself is the size. */
		min-height: calc(var(--hit) - 2px);
		border: 0;
		background: transparent;
		color: inherit;
		font: inherit;
		cursor: pointer;
	}
	.edit {
		padding: 0 var(--space-1) 0 var(--space-3);
		border-radius: var(--radius-round) 0 0 var(--radius-round);
	}
	.x {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		min-width: calc(var(--hit) - 2px);
		padding: 0;
		border-radius: 0 var(--radius-round) var(--radius-round) 0;
	}
	.chip button:hover {
		background: var(--surface-3);
	}
	.viewbar {
		display: inline-flex;
	}
	.viewbar.alone {
		margin-inline-start: auto;
	}
	.count {
		margin: 0;
		margin-inline-start: auto;
		font: var(--t-label);
		color: var(--text-2);
		font-variant-numeric: tabular-nums;
	}
</style>
