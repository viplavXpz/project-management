<script lang="ts">
	/**
	 * The phone's state in the top bar, beside the bell: Ready, On call, Offline. It is never drawn
	 * over the page. `PhoneDock` (mounted in the app layout) owns the phone and sets the state this
	 * reads.
	 */
	import { phone } from './phone.svelte';
	import { pillLabel } from './pill';

	const label = $derived(pillLabel(phone.state.dock, phone.state.onCall));
	const lit = $derived(phone.state.onCall || phone.state.dock === 'ready');
</script>

{#if phone.state.calling && label}
	<div class="pill" data-testid="phone-dock" data-state={phone.state.dock} role="status" aria-live="polite" title={phone.state.problem ?? undefined}>
		<span class="dot" data-on={lit}></span>
		<span class="text">{label}</span>
		{#if phone.state.problem}<span class="problem">Problem</span>{/if}
	</div>
{/if}

<style>
	.pill {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 32px;
		margin-right: var(--space-2);
		padding: 0 var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-round);
		font: var(--t-label);
		color: var(--text-strong);
		white-space: nowrap;
	}
	.dot {
		width: 8px;
		height: 8px;
		border-radius: 50%;
		background: var(--text-2);
	}
	.dot[data-on='true'] {
		background: var(--success);
	}
	.problem {
		color: var(--danger);
	}
	/* A phone's top bar has no room for words: the dot and the state only. */
	@media (max-width: 480px) {
		.pill {
			padding: 0 var(--space-2);
		}
	}
</style>
