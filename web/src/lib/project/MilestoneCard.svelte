<script lang="ts">
	import { untrack } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import { KIND_LABEL, STATUS_LABEL, formatDay } from '$lib/format';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { fieldCopy, messageOf, useMutator, type MutateOptions, type MutateResult } from '$lib/ui/mutate.svelte';
	import { askAccessEnds, withConsent } from './access-ends';
	import TaskRow from './TaskRow.svelte';
	import type { ChangeKind, DateChange, MilestoneKind, Person, StudioMilestone, WorkStatus } from './types';

	let {
		milestone,
		projectId,
		people,
		can,
		ready,
		planStatus,
		isFirst,
		isLast,
		onmove,
		onrequest,
		onwithdraw,
		onrecord,
		pending
	}: {
		milestone: StudioMilestone;
		projectId: string;
		people: Person[];
		can: string[];
		ready: boolean;
		planStatus: string;
		isFirst: boolean;
		isLast: boolean;
		onmove: (id: string, direction: -1 | 1, trigger: HTMLElement | null) => void;
		/** Open the request form for this milestone, preset to what to ask the client. */
		onrequest: (id: string, kind?: ChangeKind) => void;
		onwithdraw: (change: DateChange) => void;
		/** Record the client's approval (`true`) or decline of the waiting request, agreed outside the portal. */
		onrecord?: (change: DateChange, approve: boolean) => void;
		/** The request about this milestone that is waiting for the client, if any. */
		pending?: DateChange;
	} = $props();
	// While the client is confirming a sent plan, no change can be asked for (the API refuses
	// it: plan_sent), so nothing offers one.
	const planSent = $derived(planStatus === 'sent');

	const mutator = useMutator();
	const waiting = $derived(mutator.busy ? 'true' : undefined);
	const base = untrack(() => `/api/projects/${projectId}/milestones/${milestone.id}`);
	const canEdit = $derived(can.includes('milestone.edit'));
	const canTaskEdit = $derived(can.includes('task.edit'));
	const canAssign = $derived(can.includes('task.assign'));
	const canRequest = $derived(can.includes('date_change.request'));
	const canRecord = $derived(can.includes('client_decision.record') && !!onrecord);
	const tasks = $derived(milestone.tasks ?? []);
	const locked = $derived(!!milestone.agreed_date);
	const isDelivery = $derived(milestone.kind === 'delivery');
	/** Where focus goes when the button that was used is gone or disabled: the card's title. */
	let titleEl: HTMLElement | undefined = $state();
	let statusSelect: HTMLSelectElement | undefined = $state();
	let taskToggle: HTMLButtonElement | undefined = $state();

	// The card keeps its own copy of the fields: a save elsewhere on the page reloads the data
	// without wiping what someone is still typing here, and a field nobody touched here follows
	// what another producer saved.
	const fields = fieldCopy(() => ({
		name: milestone.name,
		kind: milestone.kind as MilestoneKind,
		start: milestone.planned_start,
		end: milestone.planned_end
	}));
	const f = fields.draft;
	const assignees = fieldCopy(() => ({ ids: (milestone.assignees ?? []).map((a) => a.user_id) }));
	// Template dates are placeholders until someone sets them: touching a date field counts.
	let datesTouched = $state(false);
	let showTaskForm = $state(false);
	let taskName = $state('');
	let taskStart = $state(untrack(() => milestone.planned_start));
	let taskEnd = $state(untrack(() => milestone.planned_end));
	let taskPerson = $state('');
	let message = $state('');
	/** The status being chosen, applied with its own button (never on every arrow key). */
	let statusDraft = $state<WorkStatus | null>(null);

	const datesChanged = $derived(f.start !== milestone.planned_start || f.end !== milestone.planned_end);
	const dirty = $derived(fields.dirty || (milestone.dates_placeholder && datesTouched));

	async function act<T>(fn: () => Promise<Response>, options: MutateOptions<T> = {}, confirmed = false) {
		message = '';
		const result = await mutator.run<T>(fn, { fallback: () => titleEl, ...options });
		message = messageOf(result, { confirmed });
		return result;
	}

	async function save() {
		if (mutator.busy) return;
		const name = f.name.trim();
		// Anything the client was shown changes: a sent plan goes back to Draft (or a confirmed plan
		// reopens when the milestone joins or leaves the client's plan). Say so before saving.
		const before = milestone.kind !== 'internal';
		const after = f.kind !== 'internal';
		const kindFlip = before !== after;
		const shownChange =
			(before || after) && (kindFlip || name !== milestone.name || f.kind !== milestone.kind || datesChanged);
		let confirmed = false;
		if (planStatus === 'sent' && shownChange) {
			confirmed = true;
			const ok = await confirmAction({
				title: 'Change the plan sent to the client?',
				body: 'The client sees this milestone. Saving takes the plan back to Draft: the client can no longer confirm it, and you need to send it again.',
				confirmLabel: 'Save and withdraw plan'
			});
			if (!ok) return;
		} else if (planStatus === 'confirmed' && kindFlip) {
			confirmed = true;
			const ok = await confirmAction({
				title: 'Change the confirmed plan?',
				body: 'This milestone joins or leaves the plan the client confirmed. The plan reopens and needs sending to the client again.',
				confirmLabel: 'Save and reopen plan'
			});
			if (!ok) return;
		}
		// Only what changed here: a field someone else changed meanwhile is never sent back stale.
		const changed = fields.changed();
		const body: Record<string, string> = {};
		if ('name' in changed) body.name = name;
		if ('kind' in changed) body.kind = f.kind;
		const placeholderTouched = milestone.dates_placeholder && datesTouched;
		if ('start' in changed || placeholderTouched) body.planned_start = f.start;
		if ('end' in changed || placeholderTouched) body.planned_end = f.end;
		if (Object.keys(body).length === 0) return;
		// RACE-2: new dates go with the dates this card shows; if someone moved the milestone
		// since, the server refuses (409 milestone_changed) instead of overwriting their change.
		// A rename touches no dates, so it needs no such check.
		const payload =
			body.planned_start || body.planned_end
				? { ...body, expected: { planned_start: milestone.planned_start, planned_end: milestone.planned_end } }
				: body;
		const result = await act(() => sendJson(fetch, 'PATCH', base, payload), { done: 'Milestone saved.' }, confirmed);
		if (result.status === 'ok') {
			datesTouched = false;
			// What was saved is now the server's value (a trimmed name shows trimmed).
			fields.reset(Object.keys(changed) as (keyof typeof changed)[]);
		}
	}

	async function remove() {
		// An agreed milestone comes off the plan only when the client approves: ask them instead.
		if (locked) {
			onrequest(milestone.id, 'remove');
			return;
		}
		if (mutator.busy) return;
		const clientFacing = milestone.kind !== 'internal';
		const reopens = clientFacing && planStatus === 'confirmed';
		const withdraws = clientFacing && planStatus === 'sent';
		const ok = await confirmAction({
			title: `Remove “${milestone.name}”?`,
			body: reopens
				? 'The client agreed this plan. Removing a client milestone reopens it: you then send the plan to them again to confirm.'
				: withdraws
					? 'The plan sent to the client changes, so it goes back to Draft and needs sending again.'
					: tasks.length > 0
						? `Its ${tasks.length} task(s) are removed too. This can't be undone.`
						: "This can't be undone.",
			confirmLabel: 'Remove milestone',
			danger: true
		});
		if (ok) await removeNow(false);
	}

	async function removeNow(accept: boolean) {
		const result = await act(
			() => sendJson(fetch, 'DELETE', withConsent(base, accept)),
			{ done: 'Milestone removed.', fallback: undefined },
			true
		);
		const agreed = accept ? null : await askEnds(result);
		if (agreed) await removeNow(true);
	}

	/** Ask before someone's access ends (STUDIO-2); the question replaces the refusal's message. */
	async function askEnds(result: MutateResult): Promise<boolean | null> {
		const asking = askAccessEnds(result);
		if (result.status === 'error' && result.code === 'access_ends') message = '';
		return asking;
	}

	async function applyStatus() {
		const status = statusDraft;
		if (!status || status === milestone.status) return;
		// Saved or refused, the select shows the status the milestone really has (its Set status
		// button goes, so focus goes to the select). A skipped attempt keeps the choice (and its
		// button) so it can be tried again.
		await act(() => sendJson(fetch, 'PUT', `${base}/status`, { status }), {
			done: `Status set to ${STATUS_LABEL[status]}.`,
			fallback: () => statusSelect,
			onSettled: () => (statusDraft = null)
		});
	}

	async function savePeople(acceptAccessEnds = false) {
		const ids = [...assignees.draft.ids];
		const result = await act(
			() =>
				sendJson(fetch, 'PUT', `${base}/assignees`, {
					user_ids: ids,
					...(acceptAccessEnds ? { accept_access_ends: true } : {})
				}),
			{ done: 'People saved.' },
			acceptAccessEnds
		);
		if (result.status === 'ok') {
			assignees.reset();
			return;
		}
		if (!acceptAccessEnds && (await askEnds(result))) await savePeople(true);
	}

	async function addTask(event: SubmitEvent) {
		event.preventDefault();
		await addTaskNow(false);
	}

	/** The first task takes the milestone off its whole-milestone people: that can end access too. */
	async function addTaskNow(accept: boolean) {
		const result = await act(
			() =>
				sendJson(fetch, 'POST', `${base}/tasks`, {
					name: taskName.trim(),
					planned_start: taskStart,
					planned_end: taskEnd,
					assignee_user_id: taskPerson || undefined,
					...(accept ? { accept_access_ends: true } : {})
				}),
			{
				done: 'Task added.',
				// The form closes, taking its Add task button: focus goes to the button that opens it again.
				fallback: () => taskToggle,
				onSettled: (r) => {
					if (r.status !== 'ok') return;
					taskName = '';
					showTaskForm = false;
				}
			},
			accept
		);
		if (!accept && (await askEnds(result))) await addTaskNow(true);
	}

	/** Keep the template's dates as the real ones (they stop being placeholders). */
	async function keepDates() {
		const result = await act(
			() =>
				sendJson(fetch, 'PATCH', base, {
					planned_start: milestone.planned_start,
					planned_end: milestone.planned_end
				}),
			{ done: 'Dates kept.' }
		);
		if (result.status === 'ok') {
			datesTouched = false;
			fields.reset(['start', 'end']);
		}
	}

	/** People assigned here who can no longer be assigned (a freelancer whose access ended): shown,
	 *  so they can be taken off, but never offered to anyone new. */
	const endedAssignees = $derived(
		(milestone.assignees ?? []).filter((a) => !people.some((p) => p.user_id === a.user_id))
	);

	function toggle(id: string, on: boolean) {
		assignees.draft.ids = on ? [...assignees.draft.ids, id] : assignees.draft.ids.filter((x) => x !== id);
	}
</script>

{#snippet pendingLine()}
	{#if pending}
		<p class="pending note" data-testid="pending-request">
			Waiting for the client:
			{pending.kind === 'remove'
				? 'you asked to remove this milestone.'
				: pending.kind === 'make_internal'
					? 'you asked to make this milestone internal.'
					: `you asked to move the date to ${formatDay(pending.to_date)}.`}
			{#if canRecord}
				<!-- Approving waits for a sent plan to be confirmed (the API refuses it: plan_sent). -->
				{#if !planSent}
					<button
						type="button"
						class="link-button"
						disabled={!ready}
						aria-disabled={waiting}
						aria-label="Record client's approval for {milestone.name}"
						onclick={() => pending && onrecord?.(pending, true)}>Record client's approval</button
					>
				{:else}
					<span class="muted">Approval can be recorded once the client confirms the plan.</span>
				{/if}
				<button
					type="button"
					class="link-button"
					disabled={!ready}
					aria-disabled={waiting}
					aria-label="Record client's decline for {milestone.name}"
					onclick={() => pending && onrecord?.(pending, false)}>Record client's decline</button
				>
			{/if}
			{#if canRequest}
				<button type="button" class="link-button" disabled={!ready} onclick={() => pending && onwithdraw(pending)}>
					Withdraw request
				</button>
			{/if}
		</p>
	{/if}
{/snippet}

<article class="card milestone" id="milestone-{milestone.id}" data-testid="milestone" aria-label={milestone.name}>
	<div class="top">
		<span class="kind kind-{milestone.kind}">{KIND_LABEL[milestone.kind]}</span>
		<strong class="title" tabindex="-1" data-focus-title bind:this={titleEl}>{milestone.name}</strong>
		{#if locked}
			<span class="lock" title="Agreed with the client">◆ Agreed {formatDay(milestone.agreed_date)}</span>
		{/if}
		{#if canEdit}
			<span class="moves">
				<button type="button" class="btn secondary small" disabled={!ready || isFirst} aria-disabled={waiting} aria-label="Move {milestone.name} up" onclick={(e) => onmove(milestone.id, -1, e.currentTarget)}>↑</button>
				<button type="button" class="btn secondary small" disabled={!ready || isLast} aria-disabled={waiting} aria-label="Move {milestone.name} down" onclick={(e) => onmove(milestone.id, 1, e.currentTarget)}>↓</button>
			</span>
		{/if}
	</div>

	{#if canEdit}
		<form
			onsubmit={(e) => {
				e.preventDefault();
				void save();
			}}
			oninput={() => (message = '')}
			onchange={() => (message = '')}
			novalidate
		>
			<div class="fields">
				<label>Name
					<input class="field" type="text" maxlength="120" bind:value={f.name} />
				</label>
				<label>Kind
					<select
						class="field"
						bind:value={f.kind}
						disabled={isDelivery || locked}
						aria-describedby={isDelivery ? `why-${milestone.id}` : locked ? `lock-${milestone.id}` : undefined}
					>
						<option value="review">Client review</option>
						<option value="internal">Internal</option>
						{#if isDelivery}<option value="delivery">Final delivery</option>{/if}
					</select>
				</label>
				<label>Starts
					<input class="field" type="date" bind:value={f.start} oninput={() => (datesTouched = true)} aria-invalid={message ? 'true' : undefined} aria-describedby={message ? `msg-${milestone.id}` : undefined} />
				</label>
				<label>Ends
					<input class="field" type="date" bind:value={f.end} oninput={() => (datesTouched = true)} max={milestone.agreed_date ?? undefined} aria-invalid={message ? 'true' : undefined} aria-describedby={message ? `msg-${milestone.id}` : undefined} />
				</label>
				{#if locked}
					<label>Agreed date
						<input class="field" type="date" value={milestone.agreed_date} disabled />
					</label>
				{/if}
			</div>
			{#if f.kind === 'internal'}
				<p class="hint" data-testid="internal-hint">Clients see this name and its status.</p>
			{/if}
			{#if milestone.dates_placeholder}
				<p class="note placeholder" data-testid="dates-placeholder">
					These dates came from the template. Set the real dates{f.kind !== 'internal' ? ' before sending the plan' : ''}, or keep these.
					<button
						type="button"
						class="link-button"
						disabled={!ready || datesChanged}
						aria-disabled={waiting}
						aria-label="Keep these dates for {milestone.name}"
						onclick={keepDates}>Keep these dates</button
					>
				</p>
			{/if}
			{#if isDelivery}
				<p class="muted note" id="why-{milestone.id}">
					Every plan has exactly one final delivery, so it can't be removed or changed into another kind.
				</p>
			{/if}
			{#if locked}
				<p class="muted note" id="lock-{milestone.id}">
					Locked: this date is agreed with the client. You can finish earlier; a later date needs their approval.
					{#if !isDelivery}
						Removing this milestone or making it internal needs their approval too, so its kind can't be
						changed here.
					{/if}
					{#if canRequest && !pending && planSent}
						<span data-testid="request-wait">You can ask the client for a change once they confirm the plan.</span>
					{:else if canRequest && !pending}
						<button type="button" class="link-button" disabled={!ready} onclick={() => onrequest(milestone.id, 'move')}>
							Ask the client to move it
						</button>
						{#if !isDelivery}
							<button type="button" class="link-button" disabled={!ready} onclick={() => onrequest(milestone.id, 'make_internal')}>
								Ask to make it internal
							</button>
						{/if}
					{/if}
				</p>
			{/if}
			{@render pendingLine()}
			<FormMessage {message} id={`msg-${milestone.id}`} />
			<p class="actions">
				<button type="submit" class="btn small" disabled={!ready || !dirty} aria-disabled={waiting}>Save milestone</button>
				{#if !dirty}<span class="hint inline-hint">No changes to save</span>{/if}
				{#if !isDelivery && (!locked || (canRequest && !pending && !planSent))}
					<button type="button" class="btn secondary small" disabled={!ready} aria-disabled={waiting} onclick={remove}>
						{locked ? 'Ask to remove' : 'Remove'}
					</button>
				{/if}
			</p>
		</form>
	{:else}
		<p class="muted">
			{formatDay(milestone.planned_start)} → {formatDay(milestone.planned_end)}
		</p>
		{@render pendingLine()}
		<FormMessage {message} />
	{/if}

	{#if milestone.kind === 'review'}
		<!-- Plan 4 D18: a review milestone's status follows the review (share, approval, reopen). -->
		<p class="muted" data-testid="status-follows-review">
			{STATUS_LABEL[milestone.status]} · Follows the review
		</p>
	{:else if canTaskEdit}
		<div class="statusrow">
			<label>Status
				<select
					class="field"
					bind:this={statusSelect}
					value={statusDraft ?? milestone.status}
					disabled={!ready || tasks.length > 0 || (isDelivery && milestone.status === 'done')}
					onchange={(e) => (statusDraft = e.currentTarget.value as WorkStatus)}
				>
					{#each Object.entries(STATUS_LABEL) as [value, label] (value)}
						<!-- SPEC-1: only releasing the masters finishes the final delivery. -->
						{#if !(isDelivery && value === 'done' && milestone.status !== 'done')}
							<option {value}>{label}</option>
						{/if}
					{/each}
				</select>
			</label>
			{#if statusDraft && statusDraft !== milestone.status}
				<button type="button" class="btn small" aria-disabled={waiting} onclick={applyStatus}>Set status</button>
				<button type="button" class="btn secondary small" onclick={() => (statusDraft = null)}>Cancel</button>
			{/if}
		</div>
		{#if isDelivery}
			<p class="muted note" data-testid="delivery-by-release">Done when the masters are released to the client.</p>
		{:else if tasks.length > 0}<p class="muted note">Done when all its tasks are.</p>{/if}
	{:else}
		<p class="muted">{STATUS_LABEL[milestone.status]}</p>
	{/if}

	{#if canAssign && tasks.length === 0}
		<fieldset class="people">
			<legend>Assigned to</legend>
			{#if people.length === 0 && endedAssignees.length === 0}
				<p class="muted note">No active studio people to assign yet.</p>
			{:else}
				{#each people as person (person.user_id)}
					<label class="check">
						<input type="checkbox" checked={assignees.draft.ids.includes(person.user_id)} onchange={(e) => toggle(person.user_id, e.currentTarget.checked)} />
						{person.name}
					</label>
				{/each}
				{#each endedAssignees as person (person.user_id)}
					<label class="check">
						<input type="checkbox" checked={assignees.draft.ids.includes(person.user_id)} onchange={(e) => toggle(person.user_id, e.currentTarget.checked)} />
						{person.name} (access ended)
					</label>
				{/each}
				<button type="button" class="btn secondary small" disabled={!ready} aria-disabled={waiting} onclick={() => savePeople()}>Save people</button>
			{/if}
		</fieldset>
	{:else if milestone.assignees && milestone.assignees.length > 0}
		<p class="muted">Assigned to {milestone.assignees.map((a) => a.name).join(', ')}</p>
	{/if}

	{#if milestone.tasks && (tasks.length > 0 || canTaskEdit)}
		<section class="tasks" aria-label="Tasks of {milestone.name}">
			{#if tasks.length > 0}<h3>Tasks</h3>{/if}
			<ul>
				{#each tasks as task (task.id)}
					<TaskRow
						{task}
						{milestone}
						base={`${base}/tasks/${task.id}`}
						{people}
						{ready}
						canEdit={canTaskEdit}
						{canAssign}
					/>
				{/each}
			</ul>
			<!-- A finished milestone is not split (the API refuses it: milestone_done). -->
			{#if canTaskEdit && !(tasks.length === 0 && milestone.status === 'done')}
				{#if showTaskForm}
					<form onsubmit={addTask} novalidate>
						<div class="fields">
							<label>Task name
								<input class="field" type="text" maxlength="120" bind:value={taskName} />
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
							<button type="submit" class="btn small" disabled={!ready || !taskName.trim()} aria-disabled={waiting}>Add task</button>
							<button type="button" class="btn secondary small" onclick={() => (showTaskForm = false)}>Cancel</button>
						</p>
						{#if !taskName.trim()}<p class="hint">Give the task a name to add it.</p>{/if}
					</form>
				{:else}
					<button type="button" class="btn secondary small" disabled={!ready} bind:this={taskToggle} onclick={() => (showTaskForm = true)}>
						{tasks.length === 0 ? 'Split into tasks' : 'Add a task'}
					</button>
				{/if}
			{/if}
		</section>
	{/if}
</article>

<style>
	.milestone {
		display: grid;
		gap: var(--space-3);
		padding: var(--space-4) var(--space-5);
	}
	.top {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		align-items: center;
	}
	.title {
		color: var(--text-strong);
		flex: 1 1 12rem;
		min-width: 0;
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
	.pending {
		color: var(--client);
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
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: flex-end;
	}
	.statusrow label {
		flex: 0 1 16rem;
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		margin: var(--space-2) 0 0;
	}
	.inline-hint {
		align-self: center;
		margin: 0;
	}
	.note {
		margin: var(--space-2) 0 0;
		font-size: 0.9rem;
	}
	.placeholder {
		border-left: 3px solid var(--warning);
		padding-left: var(--space-3);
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
		min-height: 44px;
		color: var(--text);
		font-size: 0.95rem;
	}
	.tasks ul {
		list-style: none;
		margin: 0 0 var(--space-3);
		padding: 0;
		display: grid;
		gap: var(--space-3);
	}
	h3 {
		font-size: 0.95rem;
	}
</style>
