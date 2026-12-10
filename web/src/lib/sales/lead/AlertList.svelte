<script lang="ts">
	/**
	 * The things above the team list that need the lead's attention, as plain sentences in a notice:
	 * a box with a small mark that is a shape, not a bare "!".
	 */
	import Icon from '$lib/ui/Icon.svelte';
	import { alertHref, alertText } from './alerts';
	import type { Alert } from './board';

	let { alerts }: { alerts: Alert[] } = $props();

	// An outlined circle with a bar and a dot: "worth a look".
	const MARK = 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 8v5M12 16h.01';
</script>

{#if alerts.length > 0}
	<ul class="alerts" aria-label="Needs your attention" data-testid="board-alerts">
		{#each alerts as a (a.kind)}
			{@const href = alertHref(a)}
			<li class="notice">
				<Icon path={MARK} size={18} />
				<span class="said">{alertText(a)}</span>
				{#if href}<a class="btn text small" {href}>Open<span class="sr-only"> {alertText(a)}</span></a>{/if}
			</li>
		{/each}
	</ul>
{/if}

<style>
	.alerts {
		list-style: none;
		margin: 0 0 var(--space-5);
		padding: 0;
		display: grid;
		gap: var(--space-2);
	}
	.notice {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: var(--hit);
		padding: var(--space-1) var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
		color: var(--text-strong);
	}
	.notice :global(svg) {
		flex: none;
		color: var(--text-2);
	}
	.said {
		flex: 1;
		min-width: 0;
	}
</style>
