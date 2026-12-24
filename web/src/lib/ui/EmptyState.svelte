<script lang="ts">
	/**
	 * EmptyState: one sentence where the first row would be, and at most one quiet button. "Nothing
	 * yet" has an action, "All done" has none, an empty filter names it and offers "Clear".
	 *
	 * ```svelte
	 * <EmptyState line="No comments for Arjun." action={{ label: 'Clear', onclick: clear }} />
	 * ```
	 */
	import ActionButton from './ActionButton.svelte';
	import type { Action } from './types';

	let { line, action, testid }: { line: string; action?: Action; testid?: string } = $props();
</script>

<div class="empty" data-testid={testid}>
	<p>{line}</p>
	{#if action}<ActionButton {action} look="quiet" />{/if}
</div>

<style>
	.empty {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-4);
		min-height: var(--row);
		/* On the content's own left edge, like the headings and rows around it (UI audit 24 Dec, no.
		   19). Inside a boxed list (List) the list gives it its rows' inset; in a flush popover, below. */
		padding: var(--space-3) 0;
	}
	/* In a flush popover (the bell's) the panel has no inset of its own: the rows' one. */
	:global(.ui-popover.flush) .empty {
		padding-inline: var(--space-2);
	}
	p {
		margin: 0;
		color: var(--text-2);
	}
</style>
