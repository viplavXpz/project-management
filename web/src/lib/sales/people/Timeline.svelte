<script lang="ts">
	/** A person's timeline, newest first: notes, calls, status changes, owner changes. */
	import { currentZone, formatInstant } from '$lib/format';
	import type { TimelineItem } from './types';
	import { entryLabel, entryLine, shortWhen } from './timeline-words';

	let { items, more, onmore, busy = false }: {
		items: TimelineItem[];
		/** There are older entries to load. */
		more: boolean;
		onmore: () => void;
		busy?: boolean;
	} = $props();

</script>

{#if items.length === 0}
	<p class="empty" data-testid="timeline-empty">Nothing yet. Add a note after your next call.</p>
{:else}
	<ol class="timeline" data-testid="timeline">
		{#each items as i (i.id)}
			<li class="entry" data-kind={i.kind}>
				<span class="when num" title={formatInstant(i.at)}>{shortWhen(i.at, currentZone())}</span>
				<span class="kind">{entryLabel(i.kind)}</span>
				<span class="text">{entryLine(i)}</span>
				{#if i.actor_name}<span class="who">{i.actor_name}</span>{/if}
			</li>
		{/each}
	</ol>
	{#if more}
		<button type="button" class="btn quiet" aria-disabled={busy} onclick={onmore}>Show older</button>
	{/if}
{/if}

<style>
	.empty {
		margin: 0;
		color: var(--text-2);
	}
	.timeline {
		list-style: none;
		margin: 0 0 var(--space-4);
		padding: 0;
	}
	.entry {
		display: grid;
		grid-template-columns: 9rem 5.5rem minmax(0, 1fr) auto;
		gap: var(--space-3);
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
	}
	.when,
	.kind,
	.who {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.text {
		min-width: 0;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		color: var(--text-strong);
	}
	@media (max-width: 767px) {
		.entry {
			grid-template-columns: minmax(0, 1fr) auto;
			grid-template-areas: 'when kind' 'text text' 'who who';
		}
		.when {
			grid-area: when;
		}
		.kind {
			grid-area: kind;
			text-align: end;
		}
		.text {
			grid-area: text;
		}
		.who {
			grid-area: who;
		}
	}
</style>
