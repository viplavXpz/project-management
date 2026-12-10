<script lang="ts">
	/**
	 * The team (design §9.4): a boxed list, a row per rep, the Check in words. The name opens the
	 * rep's day; "Behind on follow-ups" opens their late list; the "…" menu has cover for leave,
	 * move their leads and open their day.
	 */
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { teamMenu } from '../day/team';
	import { checkKind, checkText, lateListHref, repDetail, repHref, type BoardRep } from './board';

	let { reps, oncover, onmove }: {
		reps: BoardRep[];
		oncover: (repId: string) => void;
		onmove: (repId: string) => void;
	} = $props();
</script>

<List label="Team today" count={reps.length} testid="team-board">
	{#snippet empty()}
		<EmptyState line="No reps yet. Give someone the Sales rep role to start." testid="board-empty" />
	{/snippet}
	{#each reps as rep (rep.rep_id)}
		<ListRow
			name={rep.name}
			href={repHref(rep)}
			detail={repDetail(rep)}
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
	.late {
		color: inherit;
		text-decoration: none;
	}
	.late:hover :global(.ui-pill) {
		text-decoration: underline;
	}
</style>
