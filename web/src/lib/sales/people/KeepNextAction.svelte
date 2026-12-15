<script lang="ts">
	/**
	 * A status that needs no follow-up, on a lead with a next action (the owner's rule, 14 Dec):
	 * say so and let the rep remove it. Kept by default; a closed status removes it by default,
	 * since a closed lead never comes back to Today.
	 */
	import { nextActionText, type NextActionFields } from './next-action';

	let {
		person,
		closed = false,
		keep = $bindable<boolean | null>(null)
	}: {
		person: NextActionFields;
		closed?: boolean;
		/** The rep's choice; null: the default. */
		keep?: boolean | null;
	} = $props();

	const text = $derived(nextActionText(person));
	const kept = $derived(keep ?? !closed);
</script>

{#if text}
	<p class="keep" data-testid="keep-next-action">
		<span>{kept ? `Next action stays: ${text}.` : `Next action will be removed: ${text}.`}</span>
		<button type="button" class="btn quiet small" onclick={() => (keep = !kept)} data-testid="keep-next-toggle">
			{kept ? 'Remove it' : 'Keep it'}
		</button>
	</p>
{/if}

<style>
	.keep {
		margin: 0;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
