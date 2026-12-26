<script lang="ts">
	/** The line under Today's title (review 8.5): "14 leads ready", then the day's goal apart from
	 *  it, "Goal: 50 calls · 18 called", with the calls meter (the one My numbers and the team
	 *  board draw, round 5 ui M9); "+6 new leads added" when Today was topped up; and the banner
	 *  when the sales lead is looking at a rep's day. */
	import Meter from '$lib/ui/Meter.svelte';
	import { addedLine, goalLine, readyLine, viewingLine } from './today';

	let { called, target, waiting = null, viewing = null, added = 0, noneLeft = null }: {
		called: number;
		target: number;
		waiting?: number | null;
		viewing?: string | null;
		/** People listed since the page last read Today (a top-up, a hand-over). */
		added?: number;
		/** "No fresh International leads left": the hand-out found the SDR's market empty. */
		noneLeft?: string | null;
	} = $props();
</script>

<span class="line">
	{#if waiting !== null}<span class="words strong" data-testid="today-waiting">{readyLine(waiting)}</span>{/if}
	<span class="goal">
		<span class="words" data-testid="today-progress">{goalLine(called, target)}</span>
		<span class="bar"
			><Meter value={called} max={target} label="Called today" valuetext="{called} of {target} calls" testid="today-bar" /></span
		>
	</span>
</span>
<span class="added" role="status" data-testid="today-added">{addedLine(added)}</span>
{#if noneLeft}
	<span class="none" role="status" data-testid="none-left">{noneLeft}. The sales manager has been told.</span>
{/if}
{#if viewing}
	<span class="viewing" role="status" data-testid="today-viewing">{viewingLine(viewing)}. Read only.</span>
{/if}

<style>
	/* Its own row under the title (PageHeader's meta): the words never wrap, the bar takes what is
	   left, up to 8 rem. */
	.line {
		display: flex;
		align-items: center;
		gap: var(--space-3);
	}
	.goal {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-width: 0;
	}
	.words {
		flex: none;
		white-space: nowrap;
	}
	/* The meter takes what is left, up to 8 rem. */
	.bar {
		display: block;
		flex: 0 1 8rem;
		min-width: 3rem;
	}
	.added:empty {
		margin: 0;
	}
	.added {
		display: block;
		width: fit-content;
		margin-top: var(--space-1);
		color: var(--text-strong);
	}
	.none {
		display: block;
		width: fit-content;
		margin-top: var(--space-1);
		color: var(--text-strong);
	}
	.strong {
		color: var(--text-strong);
		font: var(--t-strong);
	}
	/* On a phone "14 leads ready" has its own row: with the goal line and the bar it ran 6 px past the page. */
	@media (max-width: 767px) {
		.line {
			flex-direction: column;
			align-items: flex-start;
			gap: var(--space-1);
		}
	}
	.viewing {
		display: block;
		width: fit-content;
		margin-top: var(--space-1);
		padding: 0 var(--space-2);
		border-radius: var(--radius-round);
		background: var(--surface-2);
		color: var(--text-strong);
	}
</style>
