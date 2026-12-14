<script lang="ts">
	/**
	 * The calling layout on a phone (UI redesign, Part 4): no column, one line under the lead's
	 * header, "4 of 14 · Next: Pooja Reddy". The same sentences as the column when the open lead
	 * left the list or was the last one. Draws what it is given, like `QueueColumn`.
	 */
	import { finished, position, queueHref, queueLine, type QueueRow } from './calling-queue';

	let { rows, current, ready = true, backHref = '/sales/today' }: {
		rows: QueueRow[];
		current: string;
		ready?: boolean;
		backHref?: string;
	} = $props();

	const at = $derived(position(rows, current));
	const line = $derived(queueLine(at));
	const gone = $derived(ready && at.index === 0);
	const over = $derived(ready && finished(rows, current));
</script>

{#if ready}
	<div class="queue-line" data-testid="queue-line-box">
		{#if line}<p class="line" data-testid="queue-line">{line}{#if at.next}{' · '}<a class="skip" href={queueHref(at.next.id)} aria-label="Skip to {at.next.name}" data-testid="queue-skip">Skip</a>{/if}</p>{/if}
		{#if gone}<p data-testid="queue-gone">This lead is no longer in today's list.</p>{/if}
		{#if over}
			<p data-testid="queue-last">That was the last one for today. <a href={backHref}>Back to Today</a></p>
		{/if}
	</div>
{/if}

<style>
	.queue-line {
		margin: calc(-1 * var(--space-3)) 0 var(--space-4);
		color: var(--text-2);
		font: var(--t-label);
	}
	p {
		margin: 0;
	}
	.line {
		color: var(--text-strong);
	}
	.skip {
		color: var(--text-strong);
		text-decoration: underline;
		display: inline-flex;
		align-items: center;
		min-height: var(--hit);
	}
</style>
