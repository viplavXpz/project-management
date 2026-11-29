<script lang="ts">
	import { untrack } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import { KIND_LABEL, STATUS_LABEL, formatDay } from '$lib/format';
	import type { MilestoneKind, Person, StudioMilestone, WorkStatus } from './types';

	let {
		milestone,
		projectId,
		people,
		can,
		ready,
		isFirst,
		isLast,
		run,
		onmove,
		onrequest
	}: {
		milestone: StudioMilestone;
		projectId: string;
		people: Person[];
		can: string[];
		ready: boolean;
		isFirst: boolean;
		isLast: boolean;
		run: (fn: () => Promise<Response>) => Promise<void>;
		onmove: (id: string, direction: -1 | 1) => void;
		onrequest: (id: string) => void;
	} = $props();

	const base = untrack(() => `/api/projects/${projectId}/milestones/${milestone.id}`);
	const canEdit = $derived(can.includes('milestone.edit'));
	const canTaskEdit = $derived(can.includes('task.edit'));
	const canAssign = $derived(can.includes('task.assign'));
	const canRequest = $derived(can.includes('date_change.request'));
	const tasks = $derived(milestone.tasks ?? []);
	const locked = $derived(!!milestone.agreed_date);

	// The fields start from what the page loaded; the card is rebuilt whenever they change.
	let name = $state(untrack(() => milestone.name));
	let kind = $state<MilestoneKind>(untrack(() => milestone.kind));
	let start = $state(untrack(() => milestone.planned_start));
	let end = $state(untrack(() => milestone.planned_end));
	let assigned = $state<string[]>(untrack(() => (milestone.assignees ?? []).map((a) => a.user_id)));
	let showTaskForm = $state(false);
	let taskName = $state('');
	let taskStart = $state(untrack(() => milestone.planned_start));
	let taskEnd = $state(untrack(() => milestone.planned_end));
	let taskPerson = $state('');

	const save = () =>
		run(() =>
			sendJson(fetch, 'PATCH', base, {
				name,
				kind,
				planned_start: start,
				planned_end: end
			})
		);
	const remove = () => run(() => sendJson(fetch, 'DELETE', base));
	const setStatus = (status: WorkStatus) => run(() => sendJson(fetch, 'PUT', `${base}/status`, { status }));
	const savePeople = () => run(() => sendJson(fetch, 'PUT', `${base}/assignees`, { user_ids: assigned }));
	const addTask = async () => {
		await run(() =>
			sendJson(fetch, 'POST', `${base}/tasks`, {
				name: taskName,
				planned_start: taskStart,
				planned_end: taskEnd,
				assignee_user_id: taskPerson || undefined
			})
		);
		taskName = '';
		showTaskForm = false;
	};

	function toggle(id: string, on: boolean) {
		assigned = on ? [...assigned, id] : assigned.filter((x) => x !== id);
	}
</script>

<article class="card milestone" data-testid="milestone" aria-label={milestone.name}>
	<header>
		<span class="kind kind-{milestone.kind}">{KIND_LABEL[milestone.kind]}</span>
		<strong class="title">{milestone.name}</strong>
		{#if locked}
			<span class="lock" title="Agreed with the client">◆ Agreed {formatDay(milestone.agreed_date)}</span>
		{/if}
		{#if canEdit}
			<span class="moves">
				<button type="button" class="btn secondary small" disabled={!ready || isFirst} aria-label="Move {milestone.name} up" onclick={() => onmove(milestone.id, -1)}>↑</button>
				<button type="button" class="btn secondary small" disabled={!ready || isLast} aria-label="Move {milestone.name} down" onclick={() => onmove(milestone.id, 1)}>↓</button>
			</span>
		{/if}
	</header>

	{#if canEdit}
		<div class="fields">
			<label>Name
				<input class="field" type="text" bind:value={name} />
			</label>
			<label>Kind
				<select class="field" bind:value={kind} disabled={milestone.kind === 'delivery'}>
					<option value="review">Client review</option>
					<option value="internal">Internal</option>
					{#if milestone.kind === 'delivery'}<option value="delivery">Final delivery</option>{/if}
				</select>
			</label>
			<label>Starts
				<input class="field" type="date" bind:value={start} />
			</label>
			<label>Ends
				<input class="field" type="date" bind:value={end} max={milestone.agreed_date ?? undefined} />
			</label>
			{#if locked}
				<label>Agreed date
					<input class="field" type="date" value={milestone.agreed_date} disabled />
				</label>
			{/if}
		</div>
		{#if locked}
			<p class="muted note">
				Locked: this date is agreed with the client.
				{#if canRequest}
					<button type="button" class="link" disabled={!ready} onclick={() => onrequest(milestone.id)}>
						Ask the client to move it
					</button>
				{/if}
			</p>
		{/if}
		<p class="actions">
			<button type="button" class="btn small" disabled={!ready} onclick={save}>Save milestone</button>
			{#if milestone.kind !== 'delivery'}
				<button type="button" class="btn secondary small" disabled={!ready} onclick={remove}>Remove</button>
			{/if}
		</p>
	{:else}
		<p class="muted">
			{formatDay(milestone.planned_start)} → {formatDay(milestone.planned_end)}
		</p>
	{/if}

	{#if canTaskEdit}
		<label class="statusrow">Status
			<select
				class="field"
				value={milestone.status}
				disabled={!ready || tasks.length > 0}
				onchange={(e) => setStatus(e.currentTarget.value as WorkStatus)}
			>
				{#each Object.entries(STATUS_LABEL) as [value, label] (value)}
					<option {value}>{label}</option>
				{/each}
			</select>
		</label>
		{#if tasks.length > 0}<p class="muted note">Done when all its tasks are.</p>{/if}
	{:else}
		<p class="muted">{STATUS_LABEL[milestone.status]}</p>
	{/if}

	{#if canAssign && tasks.length === 0}
		<fieldset class="people">
			<legend>Assigned to</legend>
			{#each people as person (person.user_id)}
				<label class="check">
					<input type="checkbox" checked={assigned.includes(person.user_id)} onchange={(e) => toggle(person.user_id, e.currentTarget.checked)} />
					{person.name}
				</label>
			{/each}
			<button type="button" class="btn secondary small" disabled={!ready} onclick={savePeople}>Save people</button>
		</fieldset>
	{:else if milestone.assignees && milestone.assignees.length > 0}
		<p class="muted">Assigned to {milestone.assignees.map((a) => a.name).join(', ')}</p>
	{/if}

	{#if milestone.tasks}
		<section class="tasks" aria-label="Tasks of {milestone.name}">
			{#if tasks.length > 0}<h3>Tasks</h3>{/if}
			<ul>
				{#each tasks as task (task.id + task.status + task.name + task.planned_start + task.planned_end + (task.assignee?.user_id ?? ''))}
					{@render taskRow(task)}
				{/each}
			</ul>
			{#if canTaskEdit}
				{#if showTaskForm}
					<div class="fields">
						<label>Task name
							<input class="field" type="text" bind:value={taskName} />
						</label>
						<label>Task starts
							<input class="field" type="date" bind:value={taskStart} min={milestone.planned_start} max={milestone.planned_end} />
						</label>
						<label>Task ends
							<input class="field" type="date" bind:value={taskEnd} min={milestone.planned_start} max={milestone.planned_end} />
						</label>
						{#if canAssign}
							<label>Task artist
								<select class="field" bind:value={taskPerson}>
									<option value="">Unassigned</option>
									{#each people as person (person.user_id)}
										<option value={person.user_id}>{person.name}</option>
									{/each}
								</select>
							</label>
						{/if}
					</div>
					<p class="actions">
						<button type="button" class="btn small" disabled={!ready || !taskName.trim()} onclick={addTask}>Add task</button>
						<button type="button" class="btn secondary small" onclick={() => (showTaskForm = false)}>Cancel</button>
					</p>
				{:else}
					<button type="button" class="btn secondary small" disabled={!ready} onclick={() => (showTaskForm = true)}>
						{tasks.length === 0 ? 'Split into tasks' : 'Add a task'}
					</button>
				{/if}
			{/if}
		</section>
	{/if}
</article>

{#snippet taskRow(task: import('./types').Task)}
	{@const taskBase = `${base}/tasks/${task.id}`}
	{@const row = { name: task.name, start: task.planned_start, end: task.planned_end, person: task.assignee?.user_id ?? '' }}
	<li class="task" data-testid="task">
		{#if canTaskEdit}
			<input class="field" type="text" aria-label="Task name" value={task.name} oninput={(e) => (row.name = e.currentTarget.value)} />
			<input class="field" type="date" aria-label="Task starts" value={task.planned_start} min={milestone.planned_start} max={milestone.planned_end} oninput={(e) => (row.start = e.currentTarget.value)} />
			<input class="field" type="date" aria-label="Task ends" value={task.planned_end} min={milestone.planned_start} max={milestone.planned_end} oninput={(e) => (row.end = e.currentTarget.value)} />
			{#if canAssign}
				<select class="field" aria-label="Task artist" onchange={(e) => (row.person = e.currentTarget.value)}>
					<option value="" selected={!row.person}>Unassigned</option>
					{#each people as person (person.user_id)}
						<option value={person.user_id} selected={row.person === person.user_id}>{person.name}</option>
					{/each}
				</select>
			{:else if task.assignee}
				<span class="muted">{task.assignee.name}</span>
			{/if}
			<select class="field" aria-label="Task status" disabled={!ready} onchange={(e) => run(() => sendJson(fetch, 'PUT', `${taskBase}/status`, { status: e.currentTarget.value }))}>
				{#each Object.entries(STATUS_LABEL) as [value, label] (value)}
					<option {value} selected={task.status === value}>{label}</option>
				{/each}
			</select>
			<button type="button" class="btn secondary small" disabled={!ready} onclick={() => run(() => sendJson(fetch, 'PATCH', taskBase, {
				name: row.name,
				planned_start: row.start,
				planned_end: row.end,
				...(canAssign ? { assignee_user_id: row.person || null } : {})
			}))}>Save task</button>
			<button type="button" class="btn secondary small" disabled={!ready} aria-label="Remove task {task.name}" onclick={() => run(() => sendJson(fetch, 'DELETE', taskBase))}>Remove</button>
		{:else}
			<span>{task.name}</span>
			<span class="muted">{formatDay(task.planned_start)} → {formatDay(task.planned_end)}</span>
			{#if task.assignee}<span class="muted">{task.assignee.name}</span>{/if}
			<span class="muted">{STATUS_LABEL[task.status]}</span>
		{/if}
	</li>
{/snippet}

<style>
	.milestone {
		display: grid;
		gap: var(--space-3);
		padding: var(--space-4) var(--space-5);
	}
	header {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		align-items: center;
	}
	.title {
		color: var(--text-strong);
		flex: 1;
	}
	.kind {
		font-size: 0.8rem;
		padding: 2px var(--space-3);
		border-radius: 999px;
		border: 1px solid var(--text-2);
		color: var(--text-2);
	}
	.kind-review,
	.kind-delivery {
		border-color: var(--client);
		color: var(--client);
	}
	.lock {
		color: var(--accent);
		font-size: 0.9rem;
	}
	.moves {
		display: inline-flex;
		gap: var(--space-1);
	}
	.fields {
		display: grid;
		gap: var(--space-3);
		grid-template-columns: repeat(auto-fit, minmax(10rem, 1fr));
	}
	label {
		display: grid;
		gap: var(--space-1);
		font-size: 0.85rem;
		color: var(--text-2);
	}
	.statusrow {
		max-width: 16rem;
	}
	.actions {
		display: flex;
		gap: var(--space-3);
		margin: 0;
	}
	.note {
		margin: 0;
		font-size: 0.9rem;
	}
	.link {
		background: none;
		border: 0;
		padding: 0;
		color: var(--accent);
		cursor: pointer;
		text-decoration: underline;
	}
	.people {
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		align-items: center;
	}
	.check {
		display: inline-flex;
		flex-direction: row;
		align-items: center;
		gap: var(--space-2);
		color: var(--text);
	}
	.tasks ul {
		list-style: none;
		margin: 0 0 var(--space-3);
		padding: 0;
		display: grid;
		gap: var(--space-3);
	}
	.task {
		display: grid;
		gap: var(--space-2);
		grid-template-columns: repeat(auto-fit, minmax(8rem, 1fr));
		align-items: center;
	}
	h3 {
		font-size: 0.95rem;
	}
	.small {
		min-height: 36px;
		padding: 0 var(--space-4);
	}
</style>
