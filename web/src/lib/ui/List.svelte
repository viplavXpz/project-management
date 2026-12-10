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
	 * `empty` (a snippet with an `EmptyState`) shows when `count` is 0. `bind:folded` makes the
	 * heading a button that folds the rows away ("Finished").
	 */
	import type { Snippet } from 'svelte';
	import Icon from './Icon.svelte';
	import { CHEVRON_DOWN, CHEVRON_RIGHT } from './icons';

	let { label, count, note, hideLabel = false, level = 2, foldable = false, folded = $bindable(false), empty, side, children, testid }: {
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
		empty?: Snippet;
		/** At the right of the heading: one quiet or text button ("Add"). */
		side?: Snippet;
		children?: Snippet;
		testid?: string;
	} = $props();

	const id = $props.id();
	const closed = $derived(foldable && folded);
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
