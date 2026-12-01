<script lang="ts">
	/** What the marks on the timeline mean, in words, and the holidays in view (D9, D10). */
	import { formatDay } from './dates';

	let { holidays }: { holidays: { date: string; name: string }[] } = $props();
</script>

<div class="legend" aria-label="Legend" role="note">
	<span><span class="swatch bar" aria-hidden="true"></span> Work (project code on the bar)</span>
	<span><span class="swatch done" aria-hidden="true"></span> Done</span>
	<span><span class="swatch double" aria-hidden="true"></span> Double-booked</span>
	<span><span aria-hidden="true">◆</span> Client date</span>
	<span><span aria-hidden="true">⧗</span> Change waiting for the client</span>
	<span><span class="swatch off" aria-hidden="true"></span> Non-working day</span>
	<span class="muted">Dates are IST.</span>
	<span class="hint muted">Use arrow keys to move between bars; Enter to change.</span>
	{#if holidays.length}
		<span class="holidays">
			Holidays: {#each holidays as h, i (h.date)}{i ? ', ' : ''}{formatDay(h.date)} {h.name}{/each}
		</span>
	{/if}
</div>

<style>
	.legend {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-4);
		margin: var(--space-3) 0;
		font-size: 0.8rem;
		color: var(--text-2);
	}
	.swatch {
		display: inline-block;
		width: 18px;
		height: 10px;
		vertical-align: middle;
		border-radius: 3px;
		border: 1px solid var(--border);
	}
	.bar {
		background: #7fb8e8;
	}
	.done {
		background: var(--surface-3);
	}
	.double {
		border: 2px solid var(--danger);
		background: repeating-linear-gradient(135deg, rgba(248, 112, 117, 0.3) 0 3px, transparent 3px 6px);
	}
	.off {
		background: var(--surface-2);
	}
</style>
