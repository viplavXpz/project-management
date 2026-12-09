<script lang="ts">
	/**
	 * The team board (design §9.4): a row per rep, the Check column in words. Clicking a rep opens
	 * their day. A table from 900 px; below that every row is a card.
	 */
	import Status from '$lib/ui/Status.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import { calledText, checkKind, checkText, percent, repHref, type BoardRep } from './board';

	let { reps }: { reps: BoardRep[] } = $props();
</script>

{#if reps.length === 0}
	<EmptyState line="No reps yet. Give someone the Sales rep role to start." testid="board-empty" />
{:else}
	<table class="board" aria-label="Team today">
		<thead>
			<tr>
				<th scope="col">Rep</th>
				<th scope="col">Called today</th>
				<th scope="col">Picked up</th>
				<th scope="col">Meetings (week)</th>
				<th scope="col">Late follow-ups</th>
				<th scope="col">Check</th>
			</tr>
		</thead>
		<tbody>
			{#each reps as rep (rep.rep_id)}
				<tr data-testid="board-row" data-rep={rep.rep_id}>
					<td data-label="Rep" class="name"><a href={repHref(rep)}>{rep.name}</a></td>
					<td data-label="Called today">{calledText(rep)}</td>
					<td data-label="Picked up">
						{percent(rep.pickup_rate_3d)}
						<span class="muted">team {percent(rep.team_pickup_rate_3d)}</span>
					</td>
					<td data-label="Meetings (week)">{rep.meetings_week}</td>
					<td data-label="Late follow-ups">{rep.late_follow_ups}</td>
					<td data-label="Check">
						<Status kind={checkKind(rep)} text={checkText(rep)} testid="board-check" />
					</td>
				</tr>
			{/each}
		</tbody>
	</table>
{/if}

<style>
	.board {
		width: 100%;
		border-collapse: collapse;
		margin-bottom: var(--space-5);
	}
	th {
		text-align: left;
		padding: var(--space-2) var(--space-3);
		color: var(--text-2);
		font: var(--t-label);
	}
	td {
		padding: var(--space-3);
		border-top: 1px solid var(--hairline, var(--surface-2));
		color: var(--text);
		vertical-align: middle;
	}
	.name a {
		color: var(--text-strong);
		font-weight: 600;
		text-decoration: none;
	}
	.name a:hover {
		text-decoration: underline;
	}
	.muted {
		margin-left: var(--space-2);
		color: var(--text-2);
		font-size: 0.875em;
	}
	@media (max-width: 899px) {
		.board,
		.board tbody {
			display: block;
		}
		.board thead {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip-path: inset(50%);
		}
		.board tr {
			display: grid;
			gap: var(--space-1);
			padding: var(--space-3) var(--space-4);
			border-top: 1px solid var(--hairline, var(--surface-2));
		}
		.board td {
			display: flex;
			justify-content: space-between;
			gap: var(--space-3);
			padding: 0;
			border: 0;
		}
		.board td::before {
			content: attr(data-label);
			color: var(--text-2);
		}
		.board td.name {
			font-size: 1.05em;
		}
		.board td.name::before {
			content: none;
		}
	}
</style>
