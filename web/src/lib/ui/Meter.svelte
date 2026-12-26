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
	 * everywhere; any calls at all fill at least a short bar, so 1 to 3 calls never read as a
	 * stray dot. A `meter` with its numbers, so a screen reader hears "18 of 50 calls". The parent
	 * sets the width (the meter fills its box). `expected` marks where "expected by now" falls
	 * (the board), as a percentage of the goal.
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
	/* The track is a hairline, so at 0 it does not read as a greyed control (round 4, ui no. 24);
	   what is done is a bar over it. */
	.ui-meter {
		position: relative;
		display: block;
		width: 100%;
		height: 6px;
		background: linear-gradient(var(--control-line), var(--control-line)) center / 100% 1px no-repeat;
	}
	.fill {
		display: block;
		height: 100%;
		max-width: 100%;
		border-radius: var(--radius-round);
		/* Not the accent: orange is only a page's main button. */
		background: var(--text-2);
	}
	/* Any calls at all read as a bar, not a dot. */
	.fill.some {
		min-width: 10px;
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
</style>
