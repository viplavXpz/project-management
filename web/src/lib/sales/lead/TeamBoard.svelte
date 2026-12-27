<script lang="ts">
	/**
	 * The team (design §9.4): a boxed list, a row per rep with the columns Called, Pick-up, Meetings and
	 * Check (the Check in words). The name opens the
	 * rep's day; "Behind on follow-ups" opens their late list; the "…" menu has cover for leave,
	 * move their leads and open their day (cover is rare: only in the menu, UX review 7.8).
	 * The server sends the rows worst first, the viewer's own row last. The Called bar marks
	 * where "expected by now" falls (7.1).
	 */
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import Meter from '$lib/ui/Meter.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { teamMenu } from '../day/team';
	import { groupByMarket, calledText, checkKind, checkReason, checkText, closesLine, dialsLine, expectedPercent, lastCallText, lateListHref, peopleLine, pickupHeading, repColumns, repHref, unansweredLine, type BoardRep, type BoardRepExtra } from './board';

	let { reps, pickupDays = 3, oncover, onmove }: {
		reps: (BoardRep & BoardRepExtra)[];
		pickupDays?: number;
		oncover: (repId: string) => void;
		onmove: (repId: string) => void;
	} = $props();
</script>

<div class="board">
<List
	label="Team today"
	count={reps.length}
	columns={{ name: 'Rep', detail: 'Called', next: pickupHeading(pickupDays), date: 'Meetings this week', status: 'Check', menu: true, statusWidth: '13rem' }}
	testid="team-board"
>
	{#snippet empty()}
		<EmptyState line="No reps yet. Give someone the Sales rep role to start." testid="board-empty" />
	{/snippet}
	{#each groupByMarket(reps) as group (group.label)}
	<li class="market" data-testid="board-market"><h3>{group.label}</h3></li>
	{#each group.reps as rep (rep.rep_id)}
		{@const n = repColumns(rep)}
		<!-- On a phone a row stacks and the heading row is gone: each number says what it is. -->
		{#snippet detail()}
			<span class="called">
				<span><span class="what">{'Called '}</span>{n.called}</span>
				<span class="bar"
					><Meter value={rep.dials_today} max={rep.target} label="Called today" valuetext="{calledText(rep)} calls" expected={expectedPercent(rep)} /></span
				>
				{#if peopleLine(rep)}<span class="last" data-testid="board-people">{peopleLine(rep)}</span>{/if}
				{#if lastCallText(rep.last_call_at)}<span class="last">Last call {lastCallText(rep.last_call_at)}</span>{/if}
				{#if dialsLine(rep)}<span class="last" data-testid="board-dials">{dialsLine(rep)}</span>{/if}
			</span>
		{/snippet}
		{#snippet next()}<span class="ui-cell-text"><span class="what">{`${pickupHeading(pickupDays)} `}</span>{n.pickup}</span>{/snippet}
		{#snippet date()}<span class="ui-cell-text"><span class="what">{'Meetings this week '}</span>{n.meetings}</span>{/snippet}
		<ListRow
			name={rep.name}
			href={repHref(rep)}
			{detail}
			{next}
			{date}
			menu={teamMenu(rep, { cover: oncover, move: onmove })}
			statusWidth="13rem"
			testid="board-row"
		>
			{#snippet status()}
				<span class="verdict">
				{#if !rep.away_today && rep.flags.includes('behind_on_follow_ups')}
					<a class="late" href={lateListHref(rep)} title="See {rep.name}'s late next actions">
						<Status kind={checkKind(rep)} text={checkText(rep)} testid="board-check" />
					</a>
				{:else}
					<Status kind={checkKind(rep)} text={checkText(rep)} testid="board-check" />
				{/if}
				{#if checkReason(rep)}<span class="why" data-testid="board-check-why">{checkReason(rep)}</span>{/if}
				{#if closesLine(rep)}<span class="why" data-testid="board-closes">{closesLine(rep)}</span>{/if}
				{#if unansweredLine(rep)}<span class="why" data-testid="board-unanswered">{unansweredLine(rep)}</span>{/if}
				</span>
			{/snippet}
		</ListRow>
	{/each}
	{/each}
</List>
</div>

<style>
	/* The flag's link is a compact target around the pill: 28, 36 on touch (review 4.4). */
	.late {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit-s);
	}
	.market {
		padding: var(--space-2) var(--space-4);
		border-bottom: 1px solid var(--border);
		background: var(--surface-2);
	}
	.market h3 {
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.what {
		display: none;
	}
	@media (max-width: 767px) {
		.what {
			display: inline;
			color: var(--text-2);
			/* The row is a flex box there, which drops a trailing space: the gap is a margin. */
			margin-right: 0.4em;
		}
	}
	.called {
		display: grid;
		gap: 2px;
		min-width: 0;
	}
	/* The calls meter under the number (the one Today and My numbers draw): how far through the
	   day's target, with a tick where "expected by now" falls. The words say the same. */
	.bar {
		display: block;
		max-width: 8rem;
		padding: 2px 0;
	}
	.last,
	.why {
		font: var(--t-tiny);
		color: var(--text-2);
	}
	.why {
		display: block;
		margin-top: 2px;
		white-space: normal;
	}
	.late {
		color: inherit;
		text-decoration: none;
	}
	/* The check: its pill, then the reason under it (UI audit, 23 Dec: side by side, the pill broke
	   mid-word into a round blob, "Behin / d on calls"). A long check ("Behind on calls, behind on
	   next actions", 7.1) wraps between words only, into a rounded box. */
	.verdict {
		display: grid;
		justify-items: start;
		gap: 2px;
		min-width: 0;
	}
	.verdict :global(.ui-pill) {
		white-space: normal;
		overflow-wrap: normal;
		word-break: normal;
		height: auto;
		min-height: 22px;
		padding-block: 2px;
		border-radius: 11px;
	}
	.verdict :global(.ui-pill > span) {
		overflow: visible;
	}
	.why {
		margin-top: 0;
	}
	/* A phone: the check on a line of its own under the rep's name, which keeps the width (the name
	   wrapped, "Rina / Rep", beside the pill). */
	@media (max-width: 767px) {
		.board :global(.row.has-menu) {
			grid-template-columns: minmax(0, 1fr) var(--hit);
			grid-template-areas: 'name menu' 'status menu' 'detail menu' 'next menu' 'date menu' 'action action';
		}
		.board :global(.row.has-menu .status) {
			justify-self: start;
			margin-block: var(--space-1);
		}
		/* The "…" on the name's line, not floating in the middle of the card (round 7, 3.6): a box
		   one name line high at the top, the button centred on it (it overflows into the padding). */
		.board :global(.row.has-menu .menu) {
			align-self: start;
			display: flex;
			align-items: center;
			font: var(--t-strong);
			height: 1lh;
		}
	}
	.late:hover :global(.ui-pill) {
		text-decoration: underline;
	}
</style>
