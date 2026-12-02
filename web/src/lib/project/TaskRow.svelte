<script lang="ts">
	import { STATUS_LABEL, formatDay } from '$lib/format';
	import { sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { fieldCopy, messageOf, useMutator, type MutateOptions, type MutateResult } from '$lib/ui/mutate.svelte';
	import { askAccessEnds, withConsent } from './access-ends';
	import type { Person, StudioMilestone, Task, WorkStatus } from './types';

	let {
		task,
		milestone,
		base,
		people,
		ready,
		canEdit,
		canAssign
	}: {
		task: Task;
		milestone: StudioMilestone;
		base: string;
		people: Person[];
		ready: boolean;
		canEdit: boolean;
		canAssign: boolean;
	} = $props();

	const mutator = useMutator();
	const waiting = $derived(mutator.busy ? 'true' : undefined);

	// Own copy of the fields, so changing the status never throws away an unsaved name or date,
	// and a field nobody touched here follows what someone else saved.
	const fields = fieldCopy(() => ({
		name: task.name,
		start: task.planned_start,
		end: task.planned_end,
		person: task.assignee?.user_id ?? ''
	}));
	const f = fields.draft;
	let message = $state('');
	/** The status being chosen, applied with its own button (never on every arrow key). */
	let statusDraft = $state<WorkStatus | null>(null);
	let nameInput: HTMLInputElement | undefined = $state();
	let statusSelect: HTMLSelectElement | undefined = $state();
	let row: HTMLElement | undefined = $state();
	// The assignee can no longer be assigned (a freelancer whose access ended): the select still
	// shows them, so the task never looks unassigned, and choosing someone else takes them off.
	const endedAssignee = $derived(
		task.assignee && !people.some((p) => p.user_id === task.assignee?.user_id) ? task.assignee : null
	);

	async function act<T>(fn: () => Promise<Response>, options: MutateOptions<T> = {}, confirmed = false) {
		message = '';
		const result = await mutator.run<T>(fn, { fallback: () => nameInput, ...options });
		message = messageOf(result, { confirmed });
		return result;
	}

	/** Ask before someone's access ends (STUDIO-2); the question replaces the refusal's message. */
	async function askEnds(result: MutateResult): Promise<boolean | null> {
		const asking = askAccessEnds(result);
		if (result.status === 'error' && result.code === 'access_ends') message = '';
		return asking;
	}

	async function save(event?: SubmitEvent) {
		event?.preventDefault();
		await saveNow(false);
	}

	async function saveNow(accept: boolean) {
		// Only what changed here: a field someone else changed meanwhile is never sent back stale.
		const changed = fields.changed();
		const body: Record<string, string | boolean | null> = {};
		if ('name' in changed) body.name = f.name.trim();
		if ('start' in changed) body.planned_start = f.start;
		if ('end' in changed) body.planned_end = f.end;
		if (canAssign && 'person' in changed) body.assignee_user_id = f.person || null;
		if (Object.keys(body).length === 0) return;
		if (accept) body.accept_access_ends = true;
		const result = await act(() => sendJson(fetch, 'PATCH', base, body), { done: 'Task saved.' }, accept);
		if (!accept && (await askEnds(result))) return saveNow(true);
		if (result.status === 'ok') fields.reset(Object.keys(changed) as (keyof typeof changed)[]);
	}

	async function remove() {
		if (mutator.busy) return;
		const ok = await confirmAction({
			title: `Remove the task “${task.name}”?`,
			body: "This can't be undone.",
			confirmLabel: 'Remove task',
			danger: true
		});
		// The row goes with the task: focus goes to its milestone's title.
		const card = row?.closest('article');
		const removeNow = (accept: boolean) =>
			act(
				() => sendJson(fetch, 'DELETE', withConsent(base, accept)),
				{ done: 'Task removed.', fallback: () => card?.querySelector<HTMLElement>('[data-focus-title]') },
				true
			);
		if (ok && (await askEnds(await removeNow(false)))) await removeNow(true);
	}

	async function applyStatus() {
		const status = statusDraft;
		if (!status || status === task.status) return;
		// Saved or refused, the select shows the status the task really has; its Set status button
		// goes, so focus goes to the select.
		await act(() => sendJson(fetch, 'PUT', `${base}/status`, { status }), {
			done: 'Task status saved.',
			fallback: () => statusSelect,
			onSettled: () => (statusDraft = null)
		});
	}
</script>

<li class="task" data-testid="task" bind:this={row}>
	{#if canEdit}
		<form class="row" onsubmit={save} novalidate>
			<input class="field" type="text" aria-label="Task name" maxlength="120" bind:this={nameInput} bind:value={f.name} />
			<input class="field" type="date" aria-label="Task starts" min={milestone.planned_start} max={milestone.planned_end} bind:value={f.start} />
			<input class="field" type="date" aria-label="Task ends" min={milestone.planned_start} max={milestone.planned_end} bind:value={f.end} />
			{#if canAssign}
				<select class="field" aria-label="Task artist" bind:value={f.person}>
					<option value="">Unassigned</option>
					{#each people as p (p.user_id)}
						<option value={p.user_id}>{p.name}</option>
					{/each}
					{#if endedAssignee}
						<!-- A deactivated person's name already says so ("Name (deactivated)"). -->
						<option value={endedAssignee.user_id}>
							{endedAssignee.name.endsWith('(deactivated)') ? endedAssignee.name : `${endedAssignee.name} (access ended)`}
						</option>
					{/if}
				</select>
			{:else if task.assignee}
				<span class="muted">{task.assignee.name}</span>
			{/if}
			<select
				class="field"
				aria-label="Task status"
				bind:this={statusSelect}
				value={statusDraft ?? task.status}
				disabled={!ready}
				onchange={(e) => (statusDraft = e.currentTarget.value as WorkStatus)}
			>
				{#each Object.entries(STATUS_LABEL) as [value, label] (value)}
					<option {value}>{label}</option>
				{/each}
			</select>
			{#if statusDraft && statusDraft !== task.status}
				<button type="button" class="btn small" aria-disabled={waiting} aria-label="Set status of {task.name}" onclick={applyStatus}>Set status</button>
			{/if}
			<button type="submit" class="btn secondary small" disabled={!ready || !fields.dirty} aria-disabled={waiting}>Save task</button>
			<button type="button" class="btn secondary small" disabled={!ready} aria-disabled={waiting} aria-label="Remove task {task.name}" onclick={remove}>Remove</button>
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
