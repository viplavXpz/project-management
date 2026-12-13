<script lang="ts">
	/**
	 * The team (design §9.4): a boxed list, a row per rep with the columns Called, Pick-up, Meetings and
	 * Check (the Check in words). The name opens the
	 * rep's day; "Behind on follow-ups" opens their late list; the "…" menu has cover for leave,
	 * move their leads and open their day.
	 */
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { teamMenu } from '../day/team';
	import { calledPercent, checkKind, checkReason, checkText, lastCallText, lateListHref, repColumns, repHref, type BoardRep, type BoardRepExtra } from './board';

	let { reps, oncover, onmove }: {
		reps: (BoardRep & BoardRepExtra)[];
		oncover: (repId: string) => void;
		onmove: (repId: string) => void;
	} = $props();
</script>

<List
	label="Team today"
	count={reps.length}
	columns={{ name: 'Rep', detail: 'Called', next: 'Pick-up', date: 'Meetings', status: 'Check', action: '', menu: true, statusWidth: '13rem' }}
	testid="team-board"
>
	{#snippet empty()}
		<EmptyState line="No reps yet. Give someone the Sales rep role to start." testid="board-empty" />
	{/snippet}
	{#each reps as rep (rep.rep_id)}
		{@const n = repColumns(rep)}
		<!-- On a phone a row stacks and the heading row is gone: each number says what it is. -->
		{#snippet detail()}
			<span class="called">
				<span><span class="what">Called </span>{n.called}</span>
				<span class="bar" aria-hidden="true"><span class="fill" style:width="{calledPercent(rep)}%"></span></span>
				{#if lastCallText(rep.last_call_at)}<span class="last">Last call {lastCallText(rep.last_call_at)}</span>{/if}
			</span>
		{/snippet}
		{#snippet next()}<span class="ui-cell-text"><span class="what">Pick-up </span>{n.pickup}</span>{/snippet}
		{#snippet date()}<span class="ui-cell-text"><span class="what">Meetings </span>{n.meetings}</span>{/snippet}
		<ListRow
			name={rep.name}
			href={repHref(rep)}
			{detail}
			{next}
			{date}
			action={{ label: 'Set up cover', name: `Set up cover for ${rep.name}`, onclick: () => oncover(rep.rep_id), testid: 'board-cover' }}
			menu={teamMenu(rep, { cover: oncover, move: onmove })}
			statusWidth="13rem"
			testid="board-row"
		>
			{#snippet status()}
				{#if !rep.away_today && rep.flags.includes('behind_on_follow_ups')}
					<a class="late" href={lateListHref(rep)} title="See {rep.name}'s late follow-ups">
						<Status kind={checkKind(rep)} text={checkText(rep)} testid="board-check" />
					</a>
				{:else}
					<Status kind={checkKind(rep)} text={checkText(rep)} testid="board-check" />
				{/if}
				{#if checkReason(rep)}<span class="why" data-testid="board-check-why">{checkReason(rep)}</span>{/if}
			{/snippet}
		</ListRow>
	{/each}
</List>

<style>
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
	/* A thin bar under the number: how far through the day's target. The words say the same. */
	.bar {
		display: block;
		height: 4px;
		max-width: 8rem;
		border-radius: 2px;
		background: var(--surface-3);
		overflow: hidden;
	}
	.fill {
		display: block;
		height: 100%;
		background: var(--text-2);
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
	.late:hover :global(.ui-pill) {
		text-decoration: underline;
	}
</style>
