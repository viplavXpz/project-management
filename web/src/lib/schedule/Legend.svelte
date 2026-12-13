<script lang="ts">
	/** What the marks on the timeline mean, in words, and the holidays in view (D9, D10). */
	import Icon from '$lib/ui/Icon.svelte';
	import { DIAMOND, HOURGLASS } from '$lib/ui/icons';
	import { formatDay } from './dates';

	let { holidays }: { holidays: { date: string; name: string }[] } = $props();
</script>

<div class="legend" aria-label="Legend" role="note">
	<span><span class="swatch bar" aria-hidden="true"></span> Work, one colour per project</span>
	<span><span class="swatch done" aria-hidden="true"></span> Done</span>
	<span><span class="swatch double" aria-hidden="true"></span> Double-booked</span>
	<span><span class="glyph"><Icon path={DIAMOND} size={14} /></span> Client date</span>
	<span><span class="glyph"><Icon path={HOURGLASS} size={14} /></span> Change waiting for the client</span>
	<span><span class="swatch off" aria-hidden="true"></span> Non-working day</span>
	<span><span class="swatch holiday" aria-hidden="true"></span> Holiday (hatched day)</span>
	<span><span class="swatch late" aria-hidden="true"></span> Runs past a freelancer's access end</span>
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
		font-size: 13px;
		color: var(--text-2);
	}
	.glyph {
		display: inline-flex;
		vertical-align: middle;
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
	.holiday {
		background: repeating-linear-gradient(135deg, var(--surface-3) 0 3px, var(--surface-2) 3px 6px);
	}
	.late {
		border: 2px dashed var(--warning);
	}
	.off {
		background: var(--surface-2);
	}
</style>
