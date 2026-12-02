<!--
	The studio's feedback board (Plan 4 Slice E, D27): every sent comment of the project in one
	table, with the rounds as a history above it and an extra round waiting for a Lead as a card.

	- Filters: round, status, assignee, item, and "Assigned to me" (`filterBoard`).
	- Row actions are `<StudioCardActions>`, the same control the review page's cards use: Assign
	  (a Lead), Start, Not changing (a reason the client reads), Reopen, Resolve; rows of an
	  extra round nobody has accepted show "Waiting for a Lead to accept the extra round" and
	  nothing else (the API refuses them too).
	- Bulk assign: tick rows (only rows that can be assigned have a box), pick a person.
	- "Open in review" deep-links to the version, item and comment.
	Every write is `invalidate: false` followed by a re-read of the board, so what is shown is
	what is true.
-->
<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import { api, sendJson } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import AssigneePicker from './AssigneePicker.svelte';
	import BoardThumb from './BoardThumb.svelte';
	import RequestCard from './RequestCard.svelte';
	import RoundHistory from './RoundHistory.svelte';
	import StudioCardActions from './StudioCardActions.svelte';
	import {
		allowedActions,
		filterBoard,
		selectableIds,
		toggleAll,
		toggleOne,
		type BoardFilters
	} from './board';
	import { shouldRefresh } from './review-rules';
	import { setStudioContext } from './studio-context';
	import { markSummary, studioStatusText } from './vocabulary';
	import type { CommentStudio } from './types';

	type Board = components['schemas']['FeedbackBoard'];

	let {
		projectId,
		projectName,
		projectCode,
		initial,
		people,
		me,
		can,
		previewing = false
	}: {
		projectId: string;
		projectName: string;
		projectCode: string;
		initial: Board;
		people: { user_id: string; name: string }[];
		me: string;
		can: string[];
		previewing?: boolean;
	} = $props();

	const mutator = useMutator();
	let board = $state<Board>(untrack(() => initial));
	let failed = $state(false);
	let filters = $state<BoardFilters>({ round: '', status: '', assignee: '', item: '', mine: false });
	let selected = $state(new Set<string>());
	let bulkMessage = $state('');
	/** P-14: when the board was last read, shown as "Last updated 14:05". */
	let updatedAt = $state(new Date());
	let lastRead = Date.now();

	const caps = $derived(new Set(can));
	const mayAssign = $derived(!previewing && caps.has('comment.assign'));
	const waitingRounds = $derived(
		new Set(board.rounds.filter((r) => r.extra_status === 'pending').map((r) => r.id))
	);
	const roundsForRules = $derived(board.rounds.map((r) => ({ id: r.id, extra_status: r.extra_status })));

	async function refresh() {
		try {
			const res = await api(fetch, `/api/projects/${encodeURIComponent(projectId)}/feedback`);
			if (!res.ok) {
				failed = true;
				return;
			}
			board = (await res.json()) as Board;
			failed = false;
			updatedAt = new Date();
			lastRead = Date.now();
			// Rows that left the list or can no longer be assigned drop out of the selection.
			const keep = new Set(selectableIds(board.comments, roundsForRules));
			selected = new Set([...selected].filter((id) => keep.has(id)));
		} catch {
			failed = true;
		}
	}

	// P-14: the board is read again when the tab comes back (focus, or becoming visible), so a
	// colleague's change is never a stale row someone then acts on.
	function comeBack() {
		if (document.visibilityState === 'visible' && shouldRefresh(lastRead, Date.now())) void refresh();
	}
	onMount(() => {
		window.addEventListener('focus', comeBack);
		document.addEventListener('visibilitychange', comeBack);
		return () => {
			window.removeEventListener('focus', comeBack);
			document.removeEventListener('visibilitychange', comeBack);
		};
	});

	setStudioContext({
		get projectId() {
			return projectId;
		},
		get me() {
			return me;
		},
		get mayAssign() {
			return mayAssign;
		},
		get mayResolveAny() {
			return !previewing && caps.has('comment.resolve_any');
		},
		get mayResolveOwn() {
			return !previewing && caps.has('comment.resolve_own');
		},
		get canSeeNames() {
			return people.length > 0 || caps.has('people.view_artist_names');
		},
		get waitingRounds() {
			return waitingRounds;
		},
		changed: () => void refresh()
	});

	const rows = $derived(filterBoard(board.comments, filters, me));
	const selectable = $derived(selectableIds(rows, roundsForRules));
	const allSelected = $derived(selectable.length > 0 && selectable.every((id) => selected.has(id)));

	const roundOptions = $derived(board.rounds.map((r) => ({ id: r.id, label: `Round ${r.number} · ${r.milestone_name}` })));
	const itemOptions = $derived(
		[...new Map(board.comments.map((c) => [c.item_id, c.slot_name])).entries()].map(([id, name]) => ({ id, name }))
	);
	const STATUSES = ['open', 'in_progress', 'addressed', 'reopened', 'verified', 'not_changing', 'resolved'] as const;
	const roundNumber = $derived(new Map(board.rounds.map((r) => [r.id, r.number])));

	function where(c: CommentStudio): string {
		return markSummary({ ...c.anchor, fps: c.anchor.fps ?? null });
	}

	function deepLink(c: CommentStudio): string {
		return `/projects/${projectId}/versions/${c.version_id}?item=${c.file_id}&comment=${c.id}`;
	}

	function snapshotAlt(c: CommentStudio): string {
		const frame = c.anchor.frame != null ? `Frame ${c.anchor.frame + 1} of ` : 'View of ';
		return `${frame}${c.slot_name}`;
	}

	async function bulkAssign(userId: string | null) {
		const ids = [...selected];
		if (ids.length === 0) return;
		bulkMessage = '';
		const result = await mutator.run(
			async () => {
				let last: Response | null = null;
				for (const id of ids) {
					last = await sendJson(
						fetch,
						'PUT',
						`/api/projects/${encodeURIComponent(projectId)}/comments/${encodeURIComponent(id)}/assignee`,
						{ user_id: userId }
					);
					if (!last.ok) return last;
				}
				return last!;
			},
			{
				invalidate: false,
				done: `${userId ? 'Assigned' : 'Unassigned'} ${ids.length} ${ids.length === 1 ? 'comment' : 'comments'}.`
			}
		);
		if (result.status === 'error') bulkMessage = messageOf(result);
		selected = new Set();
		await refresh();
	}
</script>

<div class="board" data-testid="feedback-board">
	<div class="head">
		<h1>Feedback</h1>
		<p class="muted">{projectName} · {projectCode}</p>
	</div>
	{#if previewing}
		<p class="muted" data-testid="preview-note">You're previewing, so the board can be read but not changed.</p>
	{/if}
	{#if failed}
		<p class="error-text" role="alert">Could not refresh the board. Reload the page to see it as it is now.</p>
	{/if}
	<p class="muted small updated" data-testid="board-updated">
		Last updated {updatedAt.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}
		<button type="button" class="link-button" onclick={() => void refresh()}>Refresh</button>
	</p>

	{#each board.requests as r (r.id)}
		<RequestCard
			{projectId}
			requestId={r.id}
			label={r.label}
			canDecide={!previewing && caps.has('extra_round.decide')}
			ondecided={refresh}
		/>
	{/each}

	<RoundHistory
		{projectId}
		rounds={board.rounds}
		audience="studio"
		canMarkNotCounted={!previewing && caps.has('round.mark_not_counted')}
		onchanged={refresh}
	/>

	<section aria-labelledby="comments-title">
		<h2 id="comments-title">Comments</h2>
		<div class="filters" role="group" aria-label="Filter the comments">
			<label>
				<span>Round</span>
				<select class="input" bind:value={filters.round}>
					<option value="">All rounds</option>
					{#each roundOptions as o (o.id)}<option value={o.id}>{o.label}</option>{/each}
				</select>
			</label>
			<label>
				<span>Status</span>
				<select class="input" bind:value={filters.status}>
					<option value="">Any status</option>
					{#each STATUSES as s (s)}<option value={s}>{studioStatusText(s)}</option>{/each}
				</select>
			</label>
			<label>
				<span>Assignee</span>
				<select class="input" bind:value={filters.assignee}>
					<option value="">Anyone</option>
					<option value="none">Not assigned</option>
					{#each people as p (p.user_id)}<option value={p.user_id}>{p.name}</option>{/each}
				</select>
			</label>
			<label>
				<span>Item</span>
				<select class="input" bind:value={filters.item}>
					<option value="">All items</option>
					{#each itemOptions as o (o.id)}<option value={o.id}>{o.name}</option>{/each}
				</select>
			</label>
			<label class="check">
				<input type="checkbox" bind:checked={filters.mine} />
				<span>Assigned to me</span>
			</label>
		</div>

		{#if mayAssign && selected.size > 0}
			<div class="bulk" role="group" aria-label="Assign the selected comments" data-testid="bulk-bar">
				<span>{selected.size} selected</span>
				{#if people.length > 0}
					<AssigneePicker {people} label="Assign selected to" id="bulk-assign" onpick={bulkAssign} />
				{/if}
				<button type="button" class="btn secondary small" aria-disabled={mutator.busy} onclick={() => !mutator.busy && bulkAssign(me)}>
					Assign selected to me
				</button>
				<button type="button" class="btn secondary small" onclick={() => (selected = new Set())}>Clear selection</button>
			</div>
			<FormMessage message={bulkMessage} />
		{/if}

		{#if rows.length === 0}
			<p class="card" data-testid="board-empty">
				{board.comments.length === 0 ? 'No feedback has been sent yet.' : 'No comments match these filters.'}
			</p>
		{:else}
			<p class="muted small" role="status" aria-live="polite">{rows.length} {rows.length === 1 ? 'comment' : 'comments'}</p>
			<div class="scroll">
				<table data-testid="board-table">
					<thead>
						<tr>
							<th scope="col">
								{#if mayAssign}
									<input
										type="checkbox"
										aria-label="Select every comment that can be assigned"
										checked={allSelected}
										disabled={selectable.length === 0}
										onchange={() => (selected = toggleAll(selected, selectable))}
									/>
								{:else}
									<span class="sr-only">Select</span>
								{/if}
							</th>
							<th scope="col">#</th>
							<th scope="col">Item</th>
							<th scope="col">Where</th>
							<th scope="col">Picture</th>
							<th scope="col">Comment</th>
							<th scope="col">Status</th>
							<th scope="col">Assignee</th>
							<th scope="col">Actions</th>
						</tr>
					</thead>
					<tbody>
						{#each rows as c (c.id)}
							{@const a = allowedActions(c, mayAssign, roundsForRules)}
							<tr data-testid="board-row" data-comment={c.id} data-status={c.status}>
								<td>
									{#if mayAssign && a.assign}
										<input
											type="checkbox"
											aria-label="Select #{c.number ?? 'note'}"
											checked={selected.has(c.id)}
											onchange={() => (selected = toggleOne(selected, c.id))}
										/>
									{/if}
								</td>
								<td>
									{#if c.number != null}#{c.number}{:else}Note{/if}
									{#if c.round_id && roundNumber.get(c.round_id)}
										<span class="muted small block">Round {roundNumber.get(c.round_id)}</span>
									{/if}
								</td>
								<td>{c.slot_name}<span class="muted small block">Version {c.version_number}</span></td>
								<td>{where(c)}</td>
								<td><BoardThumb {projectId} commentId={c.id} hasSnapshot={c.has_snapshot} alt={snapshotAlt(c)} /></td>
								<td class="body">
									{c.body}
									{#if c.not_changing_reason}
										<span class="muted small block">Not changing: {c.not_changing_reason}</span>
									{/if}
								</td>
								<td data-testid="row-status">{studioStatusText(c.status)}</td>
								<td data-testid="row-assignee">{c.assignee ? c.assignee.name : 'Not assigned'}</td>
								<td class="actions">
									<StudioCardActions comment={c} compact />
									<a class="open" href={deepLink(c)}>Open in review<span class="sr-only"> ({c.number != null ? `#${c.number}` : 'note'})</span></a>
								</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
		{/if}
	</section>
</div>

<style>
	.board {
		display: grid;
		/* A grid item may shrink below its content, so the wide table scrolls inside `.scroll`
		   and the page itself never scrolls sideways (QA-2). */
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-4);
	}
	.updated {
		margin: 0;
	}
	.head h1 {
		margin-bottom: var(--space-1);
	}
	.head p {
		margin: 0;
	}
	.filters {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		align-items: end;
		margin-bottom: var(--space-3);
	}
	.filters label {
		display: grid;
		gap: 0.25rem;
	}
	.filters .check {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 44px;
	}
	.bulk {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		align-items: center;
		padding: var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		margin-bottom: var(--space-3);
	}
	.scroll {
		/* The containing block of the table's visually hidden labels (`sr-only` is absolute), so
		   they are clipped here too and do not widen the page. */
		position: relative;
		overflow-x: auto;
		max-width: 100%;
	}
	/* QA-3: columns keep a readable width instead of being crushed to one word per line; the
	   scroll container takes the overflow on a phone. */
	table {
		width: 100%;
		min-width: 64rem;
		border-collapse: collapse;
	}
	th {
		white-space: nowrap;
	}
	td:nth-child(2),
	td:nth-child(3),
	td:nth-child(4),
	td:nth-child(7),
	td:nth-child(8) {
		min-width: 6.5rem;
	}
	td:nth-child(7),
	td:nth-child(8) {
		white-space: nowrap;
	}
	th,
	td {
		padding: var(--space-2) var(--space-3);
		text-align: left;
		vertical-align: top;
		border-bottom: 1px solid var(--border);
	}
	td.body {
		min-width: 14rem;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	td.actions {
		min-width: 19rem;
	}
	.block {
		display: block;
	}
	.small {
		font-size: 13px;
	}
	.open {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
		color: var(--text-strong);
	}
	.btn.small {
		min-height: 44px;
	}
	input[type='checkbox'] {
		width: 1.25rem;
		height: 1.25rem;
	}
</style>
