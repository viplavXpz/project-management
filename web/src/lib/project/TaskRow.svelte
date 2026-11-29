<script lang="ts">
	import { untrack } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import { STATUS_LABEL, formatDay } from '$lib/format';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import type { Person, StudioMilestone, Task } from './types';

	type Run = (fn: () => Promise<Response>, done?: string) => Promise<string>;

	let {
		task,
		milestone,
		base,
		people,
		ready,
		canEdit,
		canAssign,
		run
	}: {
		task: Task;
		milestone: StudioMilestone;
		base: string;
		people: Person[];
		ready: boolean;
		canEdit: boolean;
		canAssign: boolean;
		run: Run;
	} = $props();

	// Own copy of the fields, so changing the status never throws away an unsaved name or date.
	let name = $state(untrack(() => task.name));
	let start = $state(untrack(() => task.planned_start));
	let end = $state(untrack(() => task.planned_end));
	let person = $state(untrack(() => task.assignee?.user_id ?? ''));
	let message = $state('');

	const dirty = $derived(
		name !== task.name ||
			start !== task.planned_start ||
			end !== task.planned_end ||
			person !== (task.assignee?.user_id ?? '')
	);

	async function save(event?: SubmitEvent) {
		event?.preventDefault();
		message = await run(
			() =>
				sendJson(fetch, 'PATCH', base, {
					name: name.trim(),
					planned_start: start,
					planned_end: end,
					...(canAssign ? { assignee_user_id: person || null } : {})
				}),
			'Task saved.'
		);
	}

	async function remove() {
		const ok = await confirmAction({
			title: `Remove the task “${task.name}”?`,
			body: "This can't be undone.",
			confirmLabel: 'Remove task',
			danger: true
		});
		if (ok) message = await run(() => sendJson(fetch, 'DELETE', base), 'Task removed.');
	}

	async function setStatus(status: string) {
		message = await run(() => sendJson(fetch, 'PUT', `${base}/status`, { status }), 'Task status saved.');
	}
</script>

<li class="task" data-testid="task">
	{#if canEdit}
		<form class="row" onsubmit={save} novalidate>
			<input class="field" type="text" aria-label="Task name" maxlength="120" bind:value={name} />
			<input class="field" type="date" aria-label="Task starts" min={milestone.planned_start} max={milestone.planned_end} bind:value={start} />
			<input class="field" type="date" aria-label="Task ends" min={milestone.planned_start} max={milestone.planned_end} bind:value={end} />
			{#if canAssign}
				<select class="field" aria-label="Task artist" bind:value={person}>
					<option value="">Unassigned</option>
					{#each people as p (p.user_id)}
						<option value={p.user_id}>{p.name}</option>
					{/each}
				</select>
			{:else if task.assignee}
				<span class="muted">{task.assignee.name}</span>
			{/if}
			<select class="field" aria-label="Task status" value={task.status} disabled={!ready} onchange={(e) => setStatus(e.currentTarget.value)}>
				{#each Object.entries(STATUS_LABEL) as [value, label] (value)}
					<option {value}>{label}</option>
				{/each}
			</select>
			<button type="submit" class="btn secondary small" disabled={!ready || !dirty}>Save task</button>
			<button type="button" class="btn secondary small" disabled={!ready} aria-label="Remove task {task.name}" onclick={remove}>Remove</button>
		</form>
		<FormMessage {message} />
	{:else}
		<div class="row read">
			<span>{task.name}</span>
			<span class="muted">{formatDay(task.planned_start)} → {formatDay(task.planned_end)}</span>
			{#if task.assignee}<span class="muted">{task.assignee.name}</span>{/if}
			<span class="muted">{STATUS_LABEL[task.status]}</span>
		</div>
	{/if}
</li>

<style>
	.row {
		display: grid;
		gap: var(--space-2);
		grid-template-columns: repeat(auto-fit, minmax(8rem, 1fr));
		align-items: center;
	}
</style>
