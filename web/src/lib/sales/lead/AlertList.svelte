<script lang="ts">
	/**
	 * The things above the team list that need the lead's attention, as plain sentences in a notice:
	 * a box with a small mark that is a shape, not a bare "!". Every alert has the same shape and
	 * the same button; colour (the warning edge and mark) is kept for the urgent ones (UX review 7.8).
	 */
	import Icon from '$lib/ui/Icon.svelte';
	import { alertHref, alertKey, alertLabel, alertLeads, alertMore, alertText, alertTone } from './alerts';
	import type { Alert } from './board';

	let { alerts }: { alerts: Alert[] } = $props();
	// The serious one first.
	const ordered = $derived([...alerts].sort((a, b) => Number(alertTone(b) === 'warn') - Number(alertTone(a) === 'warn')));

	// An outlined circle with a bar and a dot: "worth a look".
	const MARK = 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 8v5M12 16h.01';
</script>

{#if alerts.length > 0}
	<ul class="alerts" aria-label="Needs your attention" data-testid="board-alerts">
		{#each ordered as a (alertKey(a))}
			{@const href = alertHref(a)}
			<li class="notice" class:warn={alertTone(a) === 'warn'} data-tone={alertTone(a)}>
				<Icon path={MARK} size={18} />
				<span class="said"
					>{alertText(a)}{#if alertLeads(a).length > 0}<span class="leads" data-testid="alert-leads"
							>{#each alertLeads(a) as l, i (l.href)}{#if i > 0}, {/if}<a href={l.href}>{l.text}</a>{/each}{#if alertMore(a)}{` ${alertMore(a)}`}{/if}</span
						>{/if}</span
				>
				{#if href}<a class="btn quiet small" {href}>{alertLabel(a)}<span class="sr-only">: {alertText(a)}</span></a>{/if}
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
	/* The serious one (nothing left to call tomorrow): a warning edge and mark, then the quieter lines. */
	.notice.warn {
		border-color: var(--warning);
	}
	.notice.warn :global(svg) {
		color: var(--warning);
	}
	.said {
		flex: 1;
		min-width: 0;
	}
	/* The leads it names, under the sentence (sdr #5). */
	.leads {
		display: block;
		margin-top: var(--space-1);
		color: var(--text-2);
	}
	.leads a {
		color: var(--text-strong);
	}
	/* A phone: the sentence keeps the width, its button under it (UI audit, 23 Dec: one word a line
	   beside the button). */
	@media (max-width: 767px) {
		.notice {
			display: grid;
			grid-template-columns: auto minmax(0, 1fr);
			gap: var(--space-2) var(--space-3);
			padding-block: var(--space-3);
		}
		.notice > :global(a) {
			grid-column: 2;
			justify-self: start;
		}
	}
</style>
