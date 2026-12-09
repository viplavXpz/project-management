<script lang="ts">
	/** A person's timeline, newest first: notes, calls, status changes, owner changes. */
	import { formatInstant } from '$lib/format';
	import type { TimelineItem } from './types';

	let { items, more, onmore, busy = false }: {
		items: TimelineItem[];
		/** There are older entries to load. */
		more: boolean;
		onmore: () => void;
		busy?: boolean;
	} = $props();

	const KIND: Record<string, string> = {
		note: 'Note',
		status: 'Status',
		owner: 'Moved',
		import: 'Import',
		meeting: 'Meeting',
		whatsapp: 'WhatsApp',
		email: 'Email',
		call: 'Call',
		onboarded: 'Onboarded'
	};

	function line(i: TimelineItem): string {
		if (i.kind === 'owner' && !i.summary) return 'Moved to another rep.';
		return i.summary;
	}
</script>

{#if items.length === 0}
	<p class="empty" data-testid="timeline-empty">Nothing yet. Add a note after your next call.</p>
{:else}
	<ol class="timeline" data-testid="timeline">
		{#each items as i (i.id)}
			<li class="entry" data-kind={i.kind}>
				<span class="when num">{formatInstant(i.at)}</span>
				<span class="kind">{KIND[i.kind] ?? i.kind}</span>
				<span class="text">{line(i)}</span>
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
		grid-template-columns: 10rem 5.5rem minmax(0, 1fr) auto;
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
