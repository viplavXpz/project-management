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
	import { checkKind, checkText, lateListHref, repColumns, repHref, type BoardRep } from './board';

	let { reps, oncover, onmove }: {
		reps: BoardRep[];
		oncover: (repId: string) => void;
		onmove: (repId: string) => void;
	} = $props();
</script>

<List
	label="Team today"
	count={reps.length}
	columns={{ name: 'Rep', detail: 'Called', next: 'Pick-up', date: 'Meetings', status: 'Check', menu: true, statusWidth: '13rem' }}
	testid="team-board"
>
	{#snippet empty()}
		<EmptyState line="No reps yet. Give someone the Sales rep role to start." testid="board-empty" />
	{/snippet}
	{#each reps as rep (rep.rep_id)}
		{@const n = repColumns(rep)}
		<!-- On a phone a row stacks and the heading row is gone: each number says what it is. -->
		{#snippet detail()}<span class="what">Called </span>{n.called}{/snippet}
		{#snippet next()}<span class="ui-cell-text"><span class="what">Pick-up </span>{n.pickup}</span>{/snippet}
		{#snippet date()}<span class="ui-cell-text"><span class="what">Meetings </span>{n.meetings}</span>{/snippet}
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
				{#if !rep.away_today && rep.flags.includes('behind_on_follow_ups')}
					<a class="late" href={lateListHref(rep)} title="See {rep.name}'s late follow-ups">
						<Status kind={checkKind(rep)} text={checkText(rep)} testid="board-check" />
					</a>
				{:else}
					<Status kind={checkKind(rep)} text={checkText(rep)} testid="board-check" />
				{/if}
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
	.late {
		color: inherit;
		text-decoration: none;
	}
	.late:hover :global(.ui-pill) {
		text-decoration: underline;
	}
</style>
