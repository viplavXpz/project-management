<script lang="ts">
	/** Today's one header line (29 Dec): the title, "4 due now · 8 in the queue", then the day's goal
	 *  apart from it, "18 of 50 calls", with a short meter (the one My numbers and the team board
	 *  draw, round 5 ui M9), and the "need an email" pill. It stands on the table's toolbar row,
	 *  before View, Filters and Columns. Under it, only when there is something to say: "+6 new
	 *  leads added", the empty market, the look at a rep's day, the outcome that waits. `called` is
	 *  the calls made, the number the board and My numbers count against the same target; the
	 *  different people called are said apart, in words only, when they differ (round 6, 2.2;
	 *  under 1440 px they are in the meter's tooltip). */
	import NeedsEmailPill from './NeedsEmailPill.svelte';
	import Menu from '$lib/ui/Menu.svelte';
	import Meter from '$lib/ui/Meter.svelte';
	import { addedLine, goalLine, peopleCalledLine, queueLine, viewingLine } from './today';

	let { called, people = null, target, waiting = null, due = null, viewing = null, reps = [], added = 0, noneLeft = null, waitingCall = null }: {
		/** Calls made today (counted, D11). */
		called: number;
		/** Different people called today. */
		people?: number | null;
		target: number;
		waiting?: number | null;
		/** Follow-ups due now, as the sidebar counts them. */
		due?: number | null;
		viewing?: string | null;
		/** Who sees every lead may look at these people's day ("Viewing: Me"); others get none. */
		reps?: { user_id: string; name: string }[];
		/** People listed since the page last read Today (a top-up, a hand-over). */
		added?: number;
		/** "No fresh International leads left": the hand-out found the SDR's market empty. */
		noneLeft?: string | null;
		/** A call with no outcome yet: whom it was with ('' when unknown). */
		waitingCall?: string | null;
	} = $props();
</script>

<div class="headline">
	<h1 tabindex="-1">Today</h1>
	{#if reps.length}
		<Menu
			triggerText="Viewing: {viewing ?? 'Me'}"
			items={[{ label: 'Me', href: '/sales/today' }, ...reps.map((r) => ({ label: r.name, href: `/sales/today?rep=${encodeURIComponent(r.user_id)}` }))]}
		/>
	{/if}
	<span class="line">
		{#if waiting !== null}<span class="words strong" data-testid="today-waiting">{queueLine(due, waiting)}</span>{/if}
		<span class="goal" title={peopleCalledLine(called, people) || undefined}>
			<span class="words" data-testid="today-progress">{goalLine(called, target)}</span>
			<span class="bar"
				><Meter value={called} max={target} label="Called today" valuetext="{called} of {target} calls" testid="today-bar" /></span
			>
		</span>
		{#if peopleCalledLine(called, people)}<span class="words people" data-testid="today-people">{peopleCalledLine(called, people)}</span>{/if}
	</span>
	<NeedsEmailPill />
</div>
<span class="sub added" role="status" data-testid="today-added">{addedLine(added)}</span>
{#if noneLeft}
	<span class="sub none" role="status" data-testid="none-left">{noneLeft}. The sales manager has been told.</span>
{/if}
{#if viewing}
	<span class="sub viewing" role="status" data-testid="today-viewing">{viewingLine(viewing)}. Read only.</span>
{/if}
{#if waitingCall !== null}
	<!-- One sentence; the way to the call is the header's one button, "Open the outcome" (round 3,
	     ui #23: a second link said the same). -->
	<p class="sub waiting" id="outcome-waiting" role="status" data-testid="outcome-waiting">
		{waitingCall ? `Your call with ${waitingCall} has no outcome yet.` : 'A call has no outcome yet.'} Save it before the next call.
	</p>
{/if}

<style>
	/* One line beside View, Filters, Columns and "Open first lead". A window too narrow for it wraps
	   whole phrases, never inside one (round 7, 2.5). */
	.headline {
		display: flex;
		flex: 1 1 auto;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-3);
		min-width: 0;
	}
	h1 {
		margin: 0;
	}
	/* The heading takes the focus from code only (as PageHeader's). */
	h1:focus {
		outline: none;
	}
	.line {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-3);
		color: var(--text-2);
		font: var(--t-label);
	}
	.goal {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.words {
		flex: none;
		white-space: nowrap;
	}
	/* The meter has no content of its own, so a shrinkable box stayed at its minimum (round 6,
	   ui #4). */
	.bar {
		display: block;
		flex: 0 0 3rem;
	}
	@media (max-width: 1439.98px) {
		.people {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip-path: inset(50%);
		}
	}
	/* A laptop: the count over the goal, in the height of a button, so that View, Filters, Columns
	   and "Open first lead" stay on the title's line down to 1093 px. */
	@media (min-width: 768px) and (max-width: 1439.98px) {
		.headline {
			gap: var(--space-1) var(--space-2);
		}
		.line {
			flex-direction: column;
			align-items: flex-start;
			gap: 0;
			line-height: 1.25rem;
		}
		/* "Open the outcome" is the wider button: at 1093 px it needs these few pixels. */
		.headline :global(.pill) {
			padding-inline: var(--space-2);
		}
	}
	/* The lines under the header: after the buttons, each on a row of its own. */
	.sub {
		order: 1;
		flex-basis: 100%;
		margin: 0;
		color: var(--text-strong);
	}
	/* Said only when it has words; it stays in the page so that they are heard. */
	.added:empty {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
	}
	.strong {
		color: var(--text-strong);
		font-weight: 600;
	}
	/* A phone: the title, the count and the goal each on a row, first on the toolbar. */
	@media (max-width: 767px) {
		.headline {
			order: -4;
			flex-basis: 100%;
		}
		h1 {
			flex-basis: 100%;
		}
		.line {
			flex-direction: column;
			align-items: flex-start;
		}
		.sub {
			order: -3;
		}
	}
</style>
