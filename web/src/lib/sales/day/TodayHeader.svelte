<script lang="ts">
	/** The line under Today's title (review 8.5): "4 due now · 8 in the queue", then the day's goal apart from
	 *  it, "Goal: 50 calls · 18 called", with the calls meter (the one My numbers and the team
	 *  board draw, round 5 ui M9); "+6 new leads added" when Today was topped up; and the banner
	 *  when the sales lead is looking at a rep's day. `called` is the calls made, the number the
	 *  board and My numbers count against the same target; the different people called are said
	 *  apart, in words only, when they differ (round 6, 2.2). */
	import Meter from '$lib/ui/Meter.svelte';
	import { addedLine, goalLine, peopleCalledLine, queueLine, viewingLine } from './today';

	let { called, people = null, target, waiting = null, due = null, viewing = null, added = 0, noneLeft = null }: {
		/** Calls made today (counted, D11). */
		called: number;
		/** Different people called today. */
		people?: number | null;
		target: number;
		waiting?: number | null;
		/** Follow-ups due now, as the sidebar counts them. */
		due?: number | null;
		viewing?: string | null;
		/** People listed since the page last read Today (a top-up, a hand-over). */
		added?: number;
		/** "No fresh International leads left": the hand-out found the SDR's market empty. */
		noneLeft?: string | null;
	} = $props();
</script>

<span class="line">
	{#if waiting !== null}<span class="words strong" data-testid="today-waiting">{queueLine(due, waiting)}</span>{/if}
	<span class="goal">
		<span class="words" data-testid="today-progress">{goalLine(called, target)}</span>
		<span class="bar"
			><Meter value={called} max={target} label="Called today" valuetext="{called} of {target} calls" testid="today-bar" /></span
		>
	</span>
	{#if peopleCalledLine(called, people)}<span class="words people" data-testid="today-people">{peopleCalledLine(called, people)}</span>{/if}
</span>
<span class="added" role="status" data-testid="today-added">{addedLine(added)}</span>
{#if noneLeft}
	<span class="none" role="status" data-testid="none-left">{noneLeft}. The sales manager has been told.</span>
{/if}
{#if viewing}
	<span class="viewing" role="status" data-testid="today-viewing">{viewingLine(viewing)}. Read only.</span>
{/if}

<style>
	/* Its own row under the title (PageHeader's meta): no phrase breaks inside, and a phrase that
	   doesn't fit goes to the next row whole, so "12 people called" never runs over the meter at
	   768-1000 px (round 7, 2.5: the goal shrank below its words and the bar). */
	.line {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-3);
	}
	.goal {
		display: flex;
		align-items: center;
		gap: var(--space-3);
	}
	.words {
		flex: none;
		white-space: nowrap;
	}
	/* The meter is 8 rem: it has no content of its own, so a shrinkable box stayed at its minimum
	   (round 6, ui #4); the header has the room at both sizes. */
	.bar {
		display: block;
		flex: 0 0 8rem;
	}
	.people {
		color: var(--text-2);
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
	/* On a phone the count has its own row: with the goal line and the bar it ran 6 px past the page. */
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
