<script lang="ts">
	/** The things above the team board that need the lead's attention, as plain sentences. */
	import { alertHref, alertText } from './alerts';
	import type { Alert } from './board';

	let { alerts }: { alerts: Alert[] } = $props();
</script>

{#if alerts.length > 0}
	<ul class="alerts" aria-label="Needs your attention" data-testid="board-alerts">
		{#each alerts as a (a.kind)}
			{@const href = alertHref(a)}
			<li>
				<span class="mark" aria-hidden="true">!</span>
				<span>{alertText(a)}</span>
				{#if href}<a href={href}>Open</a>{/if}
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
	li {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--space-2) var(--space-3);
		color: var(--text-strong);
	}
	.mark {
		font-weight: 600;
		color: var(--text-2);
	}
</style>
