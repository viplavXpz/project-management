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
		padding: var(--space-3) var(--space-4);
	}
	p {
		margin: 0;
		color: var(--text-2);
	}
</style>
