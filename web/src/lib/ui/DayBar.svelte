<script lang="ts">
	/**
	 * DayBar: how far along a waiting day count is. One block for each working day (past 10 days
	 * one continuous bar), grey while there is time, amber on the last day, red when late. The
	 * words beside it say the same, so the colour is never alone; the blocks are decoration.
	 *
	 * ```svelte
	 * <DayBar urgency={n.urgency} today={today} />            // the card: bar, words, the cost
	 * <DayBar urgency={t.urgency} today={today} size="mini" /> // a row: small bar and words
	 * ```
	 */
	import { urgencyCost, urgencyWords, type Urgency } from '$lib/urgency';

	let { urgency, today, size = 'full', due = '', cost = true }: {
		urgency: Urgency;
		today: string;
		size?: 'full' | 'mini';
		/** "Your answer by Mon 7 Dec, 18:00 IST" (client pages). */
		due?: string;
		/** The cost sentence (full size, client pages only: it names the delivery). */
		cost?: boolean;
	} = $props();

	const words = $derived(urgencyWords(urgency));
	const note = $derived(size === 'full' && cost ? urgencyCost(urgency, today) : '');
	// Late and last day fill every block; otherwise the days done so far.
	const filled = $derived(urgency.state === 'on_time' ? urgency.day : urgency.total);
	const continuous = $derived(urgency.total > 10);
</script>

<span class="daybar {size} {urgency.state}" data-testid="day-bar" data-state={urgency.state}>
	<span class="blocks" class:continuous aria-hidden="true">
		{#if continuous}
			<i class="fill" style:width="{Math.min(100, (filled / urgency.total) * 100)}%"></i>
		{:else}
			{#each Array.from({ length: urgency.total }, (_, k) => k) as k (k)}<i class:fill={k < filled}></i>{/each}
		{/if}
	</span>
	<span class="words" data-testid="day-bar-words">{words}</span>
	{#if due}<span class="due" data-testid="day-bar-due">{due}</span>{/if}
	{#if note}<span class="cost" data-testid="day-bar-cost">{note}</span>{/if}
</span>

<style>
	.daybar {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-2);
		min-width: 0;
	}
	.full {
		display: grid;
		gap: var(--space-2);
	}
	.blocks {
		display: flex;
		gap: 4px;
		min-width: 0;
	}
	.mini .blocks {
		gap: 2px;
	}
	i {
		flex: 1;
		height: 8px;
		border-radius: 2px;
		background: var(--surface-3, #3d3d3d);
		/* An empty day still has an edge, so the bar reads as "three days" on a dark row. */
		box-shadow: inset 0 0 0 1px var(--control-line);
	}
	.mini i {
		flex: none;
		width: 12px;
		height: 8px;
		border-radius: 1px;
	}
	.continuous {
		position: relative;
		height: 8px;
		border-radius: 2px;
		background: var(--surface-3, #3d3d3d);
		box-shadow: inset 0 0 0 1px var(--control-line);
		overflow: hidden;
	}
	.mini .continuous {
		width: 60px;
		height: 8px;
	}
	.continuous i {
		box-shadow: none;
		position: absolute;
		inset: 0 auto 0 0;
		height: auto;
	}
	i.fill {
		background: var(--text-2);
		box-shadow: none;
	}
	.last_day i.fill {
		background: var(--warning);
	}
	.late i.fill {
		background: var(--danger);
	}
	.words {
		font: var(--t-strong);
		color: var(--text);
	}
	.mini .words {
		font: var(--t-label);
	}
	.last_day .words {
		color: var(--warning);
	}
	.late .words {
		color: var(--danger);
	}
	.mini .due {
		flex-basis: 100%;
		font-weight: 400;
	}
	.due,
	.cost {
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
