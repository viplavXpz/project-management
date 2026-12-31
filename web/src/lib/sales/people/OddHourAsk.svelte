<script lang="ts">
	/** The odd-hour question before a meeting time is saved without booking. */
	import type { OddMeeting } from './meeting-guards';

	let { ask, onuse, onkeep }: { ask: OddMeeting; onuse: () => void; onkeep: () => void } = $props();

	// Brought into view as it shows, as the booking window's own question.
	function seen(node: HTMLElement) {
		node.scrollIntoView?.({ block: 'nearest' });
	}
</script>

<div class="ask" role="alert" use:seen data-testid="odd-hour-ask">
	<p>{ask.question}</p>
	<div class="buttons">
		{#if ask.use}<button type="button" class="btn" onclick={onuse} data-testid="odd-hour-use">{ask.use.label}</button>{/if}
		{#if ask.keep}<button type="button" class="btn quiet" onclick={onkeep} data-testid="odd-hour-keep">{ask.keep}</button>{/if}
	</div>
</div>

<style>
	.ask {
		display: grid;
		gap: var(--space-2);
	}
	p {
		margin: 0;
		color: var(--text-strong);
		font-weight: 600;
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
</style>
