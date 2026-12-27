<script lang="ts" module>
	/** How much of the track is filled, 0 to 100: none at 0 (or with no goal), never past the end. */
	export function meterPercent(value: number, max: number): number {
		if (max <= 0 || value <= 0) return 0;
		return Math.min(100, Math.round((value / max) * 100));
	}
</script>

<script lang="ts">
	/**
	 * Calls against the day's goal, drawn one way wherever it shows (round 5, ui M9): Today's
	 * header, the team board's Called column and My numbers. The same height and track
	 * everywhere: a thin outlined track, so 0 reads as an empty bar and not an underline, and a
	 * square-ended fill as long as the calls made (any calls at all show a sliver), so it never
	 * reads as a slider's knob (round 6, ui #4). A `meter` with its numbers, so a screen reader
	 * hears "18 of 50 calls". The parent sets the width (the meter fills its box). `expected`
	 * marks where "expected by now" falls (the board), as a percentage of the goal. Drawn in the
	 * text colour in Windows contrast themes (round 6, ux #5).
	 */
	let {
		value,
		max,
		label,
		valuetext,
		expected = null,
		testid
	}: {
		value: number;
		max: number;
		label: string;
		/** What a screen reader says, "18 of 50 calls"; the numbers alone when not given. */
		valuetext?: string;
		expected?: number | null;
		testid?: string;
	} = $props();

	const percent = $derived(meterPercent(value, max));
</script>

<span
	class="ui-meter"
	role="meter"
	aria-label={label}
	aria-valuemin="0"
	aria-valuemax={Math.max(0, max)}
	aria-valuenow={Math.max(0, Math.min(value, max))}
	aria-valuetext={valuetext}
	data-testid={testid}
>
	<span class="fill" class:some={percent > 0} style:width="{percent}%"></span>
	{#if expected !== null}<span class="expected" style:left="{Math.min(100, Math.max(0, expected))}%" title="Expected by now"></span>{/if}
</span>

<style>
	/* The track is a 1 px outline, not a filled grey bar, so at 0 it does not read as a greyed
	   control (round 4, ui no. 24), nor as an underline (round 6, ui #4); what is done fills it. */
	.ui-meter {
		position: relative;
		display: block;
		box-sizing: border-box;
		width: 100%;
		height: 8px;
		border: 1px solid var(--control-line);
	}
	/* Square-ended and as long as the calls made: a rounded blob on a line read as a slider's knob
	   (round 6, ui #4). */
	.fill {
		display: block;
		height: 100%;
		max-width: 100%;
		border-radius: 0;
		/* Not the accent: orange is only a page's main button. */
		background: var(--text-2);
	}
	/* Any calls at all show a sliver, never nothing. */
	.fill.some {
		min-width: 2px;
	}
	/* Where "expected by now" falls: a short upright tick across the track. */
	.expected {
		position: absolute;
		top: -2px;
		bottom: -2px;
		width: 2px;
		margin-left: -1px;
		background: var(--text-strong);
	}
	/* Contrast themes drop background colours: the fill and the tick would vanish and 45 of 50
	   would look like 0 (round 6, ux #5). The track's border is kept by the theme. */
	@media (forced-colors: active) {
		.fill,
		.expected {
			forced-color-adjust: none;
			background: CanvasText;
		}
	}
</style>
