<script lang="ts">
	/**
	 * List: a box (surface, hairline edge, rounded) holding a header row (the name, the count as a grey
	 * pill, an optional `note` and `side` at the right) and `ListRow`s separated by hairlines. `empty`
	 * shows inside the box. The container owns the space after it.
	 *
	 * ```svelte
	 * <List label="Needs you" count={rows.length}>
	 *   {#each rows as r (r.id)}<ListRow name={r.name} href={r.href} />{/each}
	 * </List>
	 * ```
	 *
	 * `<List label="Waiting on clients" count={n} note="oldest first">`.
	 *
	 * `columns` draws a heading row over the rows' cells (hidden under 768 px, where a row stacks):
	 * `<List label="People" columns={{ name: 'Person', detail: 'Next step', status: 'Status', action: '' }}>`;
	 * a column exists when its label is given ('' for a column that needs none), and the rows pass
	 * the same props (see `ListRow`, list-columns.ts). The heading row is for sight only
	 * (`aria-hidden`): every cell already says what it is.
	 *
	 * `filtered` says the list is cut down by the page's filters and gives the way out:
	 * `filtered={{ note: 'Showing 3 of 41', onclear: clear }}` draws the note and a "Clear filters"
	 * button under the heading, also when nothing is left (the `empty` snippet follows it).
	 *
	 * `empty` (a snippet with an `EmptyState`) shows when `count` is 0. `bind:folded` makes the
	 * heading a button that folds the rows away ("Finished").
	 */
	import type { Snippet } from 'svelte';
	import Icon from './Icon.svelte';
	import { CHEVRON_DOWN, CHEVRON_RIGHT } from './icons';
	import { headingCells, headingTemplate, type ListColumns } from './list-columns';

	let { label, count, note, hideLabel = false, level = 2, foldable = false, folded = $bindable(false), columns, filtered, empty, side, children, testid }: {
		/** The group's name; also the list's name for a screen reader. */
		label: string;
		count?: number;
		/** A few words at the right of the heading ("oldest first"). */
		note?: string;
		/** Keep the heading for screen readers only (the page's title already says it). A `side`
		 *  button stays in sight: the row then holds only that button. */
		hideLabel?: boolean;
		level?: 2 | 3;
		foldable?: boolean;
		folded?: boolean;
		/** Heading labels over the rows' columns. */
		columns?: ListColumns;
		/** The list is cut down by filters: the note ("Showing 3 of 41") and the way out. */
		filtered?: { note?: string; onclear: () => void };
		empty?: Snippet;
		/** At the right of the heading: one quiet or text button ("Add"). */
		side?: Snippet;
		children?: Snippet;
		testid?: string;
	} = $props();

	const id = $props.id();
	const closed = $derived(foldable && folded);
	const cells = $derived(columns ? headingCells(columns) : []);
</script>

<div class="group" data-testid={testid}>
	<div class="head" class:sr-only={hideLabel && !side}>
		<svelte:element this={`h${level}`} id="{id}-h" class="label" class:sr-only={hideLabel && !!side}>
			{#if foldable}
				<button type="button" aria-expanded={!folded} onclick={() => (folded = !folded)}>
					<Icon path={folded ? CHEVRON_RIGHT : CHEVRON_DOWN} size={16} />{label}{#if count !== undefined}{' '}<span class="num">{count}</span>{/if}
				</button>
			{:else}
				{label}{#if count !== undefined}{' '}<span class="num">{count}</span>{/if}
			{/if}
		</svelte:element>
		{#if note}<span class="note" class:sr-only={hideLabel && !!side}>{note}</span>{/if}
		<span class="gap"></span>
		{@render side?.()}
	</div>
	{#if filtered && !closed}
		<div class="filtered" data-testid="list-filtered">
			<span>{filtered.note ?? 'Filtered'}</span>
			<button type="button" class="btn text" onclick={filtered.onclear}>Clear filters</button>
		</div>
	{/if}
	{#if columns && !closed && !(count === 0 && empty)}
		<div class="cols" aria-hidden="true" style:--columns={headingTemplate(columns)} data-testid="list-columns">
			{#each cells as c (c.key)}<span class="col {c.key}">{c.label}</span>{/each}
		</div>
	{/if}
	{#if count === 0 && empty}
		{@render empty()}
	{:else if !closed && children}
		<!-- The role is written out: Safari drops it from a list without bullets. -->
		<!-- svelte-ignore a11y_no_redundant_roles -->
		<ul role="list" aria-labelledby="{id}-h">
			{@render children()}
		</ul>
	{/if}
</div>

<style>
	.group {
		margin: 0 0 var(--space-6);
		background: var(--surface-1);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		overflow: clip;
	}
	/* Its EmptyState stands where the first row would: at the rows' inset. */
	.group > :global(.empty) {
		padding-inline: var(--space-4);
	}
	.head {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: var(--hit);
		padding: 0 var(--space-4);
		border-bottom: 1px solid var(--border);
	}
	/* Nothing under the header (folded): no line. */
	.head:last-child {
		border-bottom: 0;
	}
	.gap {
		flex: 1;
	}
	.label {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		margin: 0;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.num {
		display: inline-flex;
		align-items: center;
		min-height: 20px;
		padding: 0 var(--space-2);
		border-radius: var(--radius-round);
		background: var(--surface-3);
		color: var(--text-2);
		font: var(--t-tiny);
	}
	.note {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	button {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
		padding: 0 var(--space-2) 0 0;
		border: 0;
		background: none;
		color: inherit;
		font: inherit;
		cursor: pointer;
	}
	button:hover {
		color: var(--text-strong);
	}
	.filtered {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-3);
		padding: var(--space-1) var(--space-4);
		border-bottom: 1px solid var(--border);
		background: var(--surface-2);
		font: var(--t-label);
		font-weight: 400;
		color: var(--text);
	}
	/* The rows' own padding and gap, so a label stands over its cells. */
	.cols {
		display: grid;
		grid-template-columns: var(--columns);
		gap: 0 var(--space-4);
		align-items: end;
		padding: var(--space-2) var(--space-4);
		border-bottom: 1px solid var(--border);
		font: var(--t-label);
		font-weight: 500;
		color: var(--text-2);
	}
	.col {
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.col.action {
		justify-self: end;
	}
	@media (max-width: 767px) {
		.cols {
			display: none;
		}
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	/* The last row needs no line: the box has its own edge. */
	ul > :global(li:last-child) {
		border-bottom: 0;
	}
</style>
