<script lang="ts">
	/**
	 * List: a group of `ListRow`s under a small heading with a count. No box round it, a hairline
	 * between rows. The container owns the space after it.
	 *
	 * ```svelte
	 * <List label="Needs you" count={rows.length}>
	 *   {#each rows as r (r.id)}<ListRow name={r.name} href={r.href} />{/each}
	 * </List>
	 * ```
	 *
	 * `empty` (a snippet with an `EmptyState`) shows when `count` is 0. `bind:folded` makes the
	 * heading a button that folds the rows away ("Finished").
	 */
	import type { Snippet } from 'svelte';
	import Icon from './Icon.svelte';
	import { CHEVRON_DOWN, CHEVRON_RIGHT } from './icons';

	let { label, count, hideLabel = false, level = 2, foldable = false, folded = $bindable(false), empty, side, children, testid }: {
		/** The group's name; also the list's name for a screen reader. */
		label: string;
		count?: number;
		/** Keep the heading for screen readers only (the page's title already says it). */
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
	<div class="head" class:sr-only={hideLabel}>
		<svelte:element this={`h${level}`} id="{id}-h" class="label">
			{#if foldable}
				<button type="button" aria-expanded={!folded} onclick={() => (folded = !folded)}>
					<Icon path={folded ? CHEVRON_RIGHT : CHEVRON_DOWN} size={16} />{label}{#if count !== undefined}{' '}<span class="num">{count}</span>{/if}
				</button>
			{:else}
				{label}{#if count !== undefined}{' '}<span class="num">{count}</span>{/if}
			{/if}
		</svelte:element>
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
	}
	.head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		min-height: var(--space-6);
		border-bottom: 1px solid var(--border);
	}
	.label {
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	button {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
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
</style>
