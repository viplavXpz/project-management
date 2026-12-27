<!--
	One milestone in the side panel: name, kind and dates with one Save; person, status and tasks
	changed in place; the question to the client for anything agreed. Mounted once per milestone
	(`{#key}`), so typed text never moves to another one.
-->
<script lang="ts">
	import { personHint } from '$lib/project/person-hint';
	import { untrack } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import { STATUS_LABEL, formatInstant, rowDay } from '$lib/format';
	import { askAccessEnds, withConsent } from '$lib/project/access-ends';
	import { viaPhrase } from '$lib/project/history';
	import type { ChangeKind, DateChange, MilestoneKind, Person, StudioMilestone, Task } from '$lib/project/types';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import InlineEdit from '$lib/ui/InlineEdit.svelte';
	import OverflowMenu from '$lib/ui/OverflowMenu.svelte';
	import Select from '$lib/ui/Select.svelte';
	import Status from '$lib/ui/Status.svelte';
	import type { StatusKind } from '$lib/ui/icons';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { fieldCopy, messageOf, useMutator, type MutateOptions, type MutateResult } from '$lib/ui/mutate.svelte';
	import { createQueue } from '$lib/ui/queue';
	import type { DayRange, Option } from '$lib/ui/types';
	import PeopleCell from './PeopleCell.svelte';
	import StatusCell from './StatusCell.svelte';
	import { KIND_HINT, reviewFacts, versionTitle, type Row } from './milestones';
	import { askPlanChange } from './plan-change';

	const KINDS: Option[] = [
		{ value: 'review', label: 'Review' },
		{ value: 'internal', label: 'Internal' }
	];

	let {
		milestone,
		row,
		projectId,
		people,
		can,
		ready,
		planStatus,
		today,
		changes,
		held = false,
		dirty = $bindable(false),
		formId,
		onrequest,
		onwithdraw,
		onsaid,
		onreopen,
		onremove
	}: {
		milestone: StudioMilestone;
		row: Row;
		projectId: string;
		people: Person[];
		can: string[];
		ready: boolean;
		planStatus: string;
		today: string;
		/** Every request about this milestone, newest first. */
		changes: DateChange[];
		/** The project is on hold: nothing is late. */
		held?: boolean;
		dirty?: boolean;
		/** The form the panel's Save button belongs to. */
		formId: string;
		onrequest: (kind: ChangeKind, to?: string) => void;
		onwithdraw: (change: DateChange) => void;
		/** Record the client's answer to the waiting request; absent without the right. */
		onsaid?: (change: DateChange) => void;
		/** Reopen a completed review; absent without the right. */
		onreopen?: () => void;
		onremove: () => void;
	} = $props();

	const mutator = useMutator();
	const base = untrack(() => `/api/projects/${projectId}/milestones/${milestone.id}`);
	const canEdit = $derived(can.includes('milestone.edit'));
	const canTaskEdit = $derived(can.includes('task.edit'));
	const canAssign = $derived(can.includes('task.assign'));
	const canRequest = $derived(can.includes('date_change.request'));
	const tasks = $derived(milestone.tasks ?? []);
	const locked = $derived(!!milestone.agreed_date);
	const isDelivery = $derived(milestone.kind === 'delivery');
	const pending = $derived(changes.find((c) => c.status === 'pending'));
	const earlier = $derived(changes.filter((c) => c.status !== 'pending'));
	const planSent = $derived(planStatus === 'sent');

	// The panel keeps its own copy of the fields: a save elsewhere on the page reloads the data
	// without wiping what someone is typing here, and an untouched field follows the server.
	const fields = fieldCopy(() => ({
		name: milestone.name,
		kind: milestone.kind as MilestoneKind,
		start: milestone.planned_start,
		end: milestone.planned_end
	}));
	const f = fields.draft;
	let datesTouched = $state(false);
	let message = $state('');
	const datesChanged = $derived(f.start !== milestone.planned_start || f.end !== milestone.planned_end);
	const changed = $derived(fields.dirty || (milestone.dates_placeholder && datesTouched));
	$effect(() => {
		dirty = changed || taskName.trim() !== '';
	});

	async function act<T>(fn: () => Promise<Response>, options: MutateOptions<T> = {}, confirmed = false) {
		message = '';
		// The Save button goes with the change it saved: the panel's title takes the focus.
		const result = await mutator.run<T>(fn, { fallback: () => document.querySelector<HTMLElement>('.ui-side__head h2'), ...options });
		message = messageOf(result, { confirmed });
		return result;
	}

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (mutator.busy || !changed) return;
		const name = f.name.trim();
		if (!name) {
			message = 'Enter a name.';
			return;
		}
		// Past the agreed date only with the client: the same question the date cell asks.
		if (milestone.agreed_date && f.end > milestone.agreed_date && canRequest && !pending && !planSent) {
			onrequest('move', f.end);
			return;
		}
		const before = milestone.kind !== 'internal';
		const after = f.kind !== 'internal';
		const shown = (before || after) && (before !== after || name !== milestone.name || f.kind !== milestone.kind || datesChanged);
		const asks = { what: 'edit' as const, shown, joins: before !== after };
		const confirmed = (planStatus === 'sent' && shown) || (planStatus === 'confirmed' && before !== after);
		if (!(await askPlanChange(planStatus, asks))) return;
		// Only what changed here: a field someone else changed meanwhile is never sent back stale.
		const sent = fields.changed();
		const body: Record<string, unknown> = {};
		if ('name' in sent) body.name = name;
		if ('kind' in sent) body.kind = f.kind;
		const touched = milestone.dates_placeholder && datesTouched;
		if ('start' in sent || touched) body.planned_start = f.start;
		if ('end' in sent || touched) body.planned_end = f.end;
		if (Object.keys(body).length === 0) return;
		// RACE-2: new dates go with the dates this panel shows, so a colleague's move is never
		// overwritten (409 milestone_changed).
		if (body.planned_start || body.planned_end) {
			body.expected = { planned_start: milestone.planned_start, planned_end: milestone.planned_end };
		}
		const result = await act(() => sendJson(fetch, 'PATCH', base, body), { done: 'Milestone saved.', onOk: () => fields.saved(sent) }, confirmed);
		if (result.status === 'ok') datesTouched = false;
	}

	/** Keep the template's dates as the real ones. */
	async function keepDates() {
		const result = await act(
			() => sendJson(fetch, 'PATCH', base, { planned_start: milestone.planned_start, planned_end: milestone.planned_end }),
			{ done: 'Dates kept.' }
		);
		if (result.status === 'ok') {
			datesTouched = false;
			fields.reset(['start', 'end']);
		}
	}

	// ---- tasks: each saved in place, in the order it was changed
	const queues = new Map<string, ReturnType<typeof createQueue>>();
	const queueOf = (id: string) => {
		if (!queues.has(id)) queues.set(id, createQueue());
		return queues.get(id)!;
	};
	let taskName = $state('');
	let taskInput = $state<HTMLInputElement>();

	async function endsAccess(result: MutateResult): Promise<boolean | null> {
		const asking = askAccessEnds(result);
		if (result.status === 'error' && result.code === 'access_ends') message = '';
		return asking;
	}
	/** Save one field of a task; someone's access ending is asked about first. */
	async function patchTask(task: Task, body: Record<string, unknown>): Promise<Response | null> {
		const url = `${base}/tasks/${task.id}`;
		const res = await sendJson(fetch, 'PATCH', url, body);
		if (res.status !== 409) return res;
		const code = ((await res.clone().json().catch(() => null)) as { error?: string } | null)?.error ?? null;
		const agreed = await askAccessEnds({ status: 'error', message: '', code, res: res.clone() });
		return agreed === null ? res : agreed ? sendJson(fetch, 'PATCH', url, { ...body, accept_access_ends: true }) : null;
	}
	/** The first task takes the milestone off its whole-milestone people: that can end access too. */
	async function addTask(accept = false) {
		const name = taskName.trim();
		if (!name) {
			message = 'Give the task a name.';
			taskInput?.focus();
			return;
		}
		const result = await act(
			() =>
				sendJson(fetch, 'POST', `${base}/tasks`, {
					name,
					planned_start: milestone.planned_start,
					planned_end: milestone.planned_end,
					...(accept ? { accept_access_ends: true } : {})
				}),
			{ done: 'Task added.', onOk: () => void (taskName = ''), fallback: () => taskInput },
			accept
		);
		if (!accept && (await endsAccess(result))) await addTask(true);
	}
	async function removeTask(task: Task) {
		if (mutator.busy) return;
		const ok = await confirmAction({ title: `Remove the task “${task.name}”?`, body: "This can't be undone.", confirmLabel: 'Remove task', danger: true });
		if (!ok) return;
		const remove = (accept: boolean) =>
			act(() => sendJson(fetch, 'DELETE', withConsent(`${base}/tasks/${task.id}`, accept)), { done: 'Task removed.', fallback: () => taskInput }, true);
		if (await endsAccess(await remove(false))) await remove(true);
	}
	const taskPeople = (task: Task) => {
		const a = task.assignee;
		const ended = a && !people.some((p) => p.user_id === a.user_id);
		return [
			...people.map((p) => ({ value: p.user_id, label: p.name, hint: personHint(p) || undefined })),
			...(ended ? [{ value: a.user_id, label: a.name.endsWith('(deactivated)') ? a.name : `${a.name} (access ended)` }] : [])
		];
	};

	const askedFor = (c: DateChange) =>
		c.kind === 'remove' ? 'take it off the plan' : c.kind === 'make_internal' ? 'make it internal' : `move it from ${rowDay(c.from_date, today)} to ${rowDay(c.to_date, today)}`;
	function answered(c: DateChange): string {
		if (c.status === 'withdrawn') return `Withdrawn ${c.decided_by ? `by ${c.decided_by.name} ` : ''}on ${formatInstant(c.decided_at)}`;
		const word = c.status === 'approved' ? 'Yes' : 'No, the date stayed';
		if (c.on_behalf) return `${word}, ${viaPhrase(c.on_behalf.via)} ${rowDay(c.on_behalf.agreed_on, today)}. Recorded by ${c.on_behalf.recorded_by.name}`;
		return `${word}${c.decided_by ? `, ${c.decided_by.name}` : ''} on ${formatInstant(c.decided_at)}`;
	}
</script>

<article aria-label={milestone.name} data-testid="milestone-panel">
	{#if pending}
		<div class="pending" data-testid="pending-request">
			<p>Waiting for the client: you asked to {askedFor(pending)}.</p>
			<div class="acts">
				{#if onsaid}<button type="button" class="btn quiet" onclick={() => onsaid(pending)}>Record the client's answer</button>{/if}
				{#if canRequest}<button type="button" class="btn quiet small" onclick={() => onwithdraw(pending)}>Withdraw request</button>{/if}
			</div>
		</div>
	{/if}

	{#if canEdit}
		<form id={formId} onsubmit={save} oninput={() => (message = '')} onchange={() => (message = '')} novalidate>
			<Field label="Name" width="full">
				{#snippet children(a)}<input class="input" type="text" maxlength="120" bind:value={f.name} {...a.input} />{/snippet}
			</Field>
			<div class="two">
				<Field label="Starts" width="full">
					{#snippet children(a)}<DatePicker bind:value={f.start} label="Starts" onValueChange={() => ((datesTouched = true), (message = ''))} {...a.kit} invalid={!!message} />{/snippet}
				</Field>
				<Field label="Ends" width="full">
					{#snippet children(a)}<DatePicker bind:value={f.end} label="Ends" onValueChange={() => ((datesTouched = true), (message = ''))} {...a.kit} invalid={!!message} />{/snippet}
				</Field>
			</div>
			{#if milestone.dates_placeholder}
				<p class="warn" data-testid="dates-placeholder">
					These dates came from the template.
					<button type="button" class="btn quiet small" aria-label="Keep these dates for {milestone.name}" disabled={!ready || datesChanged} onclick={keepDates}>Keep these dates</button>
				</p>
			{/if}
			{#if locked}
				<div class="agreed">
					<p>Agreed with the client: <strong data-testid="agreed-date">{rowDay(milestone.agreed_date, today)}</strong></p>
					{#if canRequest && !pending}
						{#if planSent}
							<p class="muted" data-testid="request-wait">You can ask the client for a change once they confirm the plan.</p>
						{:else}
							<div class="acts">
								<button type="button" class="btn quiet" onclick={() => onrequest('move')}>Ask for a new date</button>
							</div>
						{/if}
					{/if}
				</div>
			{/if}
			{#if !isDelivery}
				<Field label="Kind" hint={locked ? 'Agreed with the client: ask them to make it internal' : KIND_HINT[f.kind]} width="full">
					{#snippet children(a)}
						<Select bind:value={f.kind} options={KINDS} disabled={locked} onValueChange={() => (message = '')} {...a.kit} />
					{/snippet}
				</Field>
			{/if}
		</form>
	{:else}
		<p>{rowDay(milestone.planned_start, today)} to {rowDay(milestone.planned_end, today)}</p>
		{#if locked}<p>Agreed with the client: <strong>{rowDay(milestone.agreed_date, today)}</strong></p>{/if}
	{/if}
	<FormMessage {message} />

	<dl>
		<div>
			<dt>People</dt>
			<dd><PeopleCell {milestone} {projectId} {people} {canAssign} /></dd>
		</div>
		<div>
			<dt>Status</dt>
			<dd>
				<StatusCell {milestone} {row} {projectId} canEdit={canTaskEdit} {held} />
				{#if milestone.kind === 'review'}
					<p class="muted" data-testid="status-follows-review">{STATUS_LABEL[milestone.status]}. Follows the review</p>
				{:else if isDelivery}
					<p class="muted" data-testid="delivery-by-release">Done when the files are delivered</p>
				{:else if tasks.length > 0}<p class="muted">Done when all its tasks are</p>{/if}
			</dd>
		</div>
		{#if row.latest_version}
			<div>
				<dt>{row.latest_version.is_final ? 'Files' : 'Version'}</dt>
				<dd>
					<a href={row.latest_version.is_final ? `/projects/${projectId}/files#finals` : `/projects/${projectId}/versions/${row.latest_version.id}`}>{versionTitle(row, today)}</a>
					{#if reviewFacts(row, today, held).length > 0}<p class="muted">{reviewFacts(row, today, held).join(', ')}</p>{/if}
				</dd>
			</div>
		{/if}
	</dl>
	{#if onreopen}
		<p><button type="button" class="btn quiet" onclick={onreopen}>Reopen review</button></p>
	{/if}

	{#if milestone.tasks && (tasks.length > 0 || canTaskEdit)}
		<section aria-label="Tasks of {milestone.name}">
			<h3>Tasks</h3>
			{#if tasks.length > 0}
				<ul>
					{#each tasks as task (task.id)}
						{@const queue = queueOf(task.id)}
						<li data-testid="task">
							<div class="task">
								<div class="strong">
									<InlineEdit as="text" label="name of {task.name}" maxlength={120} value={task.name} readonly={!canTaskEdit} {queue} save={(name) => patchTask(task, { name })} done={(name) => `Renamed to ${name}`} />
								</div>
								<InlineEdit
									as="dates"
									label="Dates of {task.name}"
									value={{ start: task.planned_start, end: task.planned_end }}
									min={milestone.planned_start}
									max={milestone.planned_end}
									readonly={!canTaskEdit}
									{queue}
									save={(v: DayRange) => patchTask(task, { planned_start: v.start, planned_end: v.end })}
									done="Task saved"
								/>
								<InlineEdit
									as="person"
									label="Person on {task.name}"
									required={false}
									value={task.assignee?.user_id ?? ''}
									options={taskPeople(task)}
									placeholder={canAssign ? 'Not assigned · Assign' : '–'}
									readonly={!canTaskEdit || !canAssign}
									{queue}
									save={(id) => patchTask(task, { assignee_user_id: id || null })}
									done="Task saved"
								/>
								{#if canTaskEdit}
									<InlineEdit
										as="status"
										label="Status of {task.name}"
										value={task.status as StatusKind}
										states={['not_started', 'in_progress', 'done']}
										{queue}
										save={(status) => sendJson(fetch, 'PUT', `${base}/tasks/${task.id}/status`, { status })}
										done="Task status saved"
									/>
								{:else}<Status kind={task.status as StatusKind} />{/if}
							</div>
							{#if canTaskEdit}
								<OverflowMenu label="More for {task.name}" items={[{ label: 'Remove task', danger: true, onselect: () => void removeTask(task) }]} />
							{/if}
						</li>
					{/each}
				</ul>
			{/if}
			<!-- A finished milestone is not split (the API refuses it: milestone_done). -->
			{#if canTaskEdit && !(tasks.length === 0 && milestone.status === 'done')}
				<form
					class="add"
					onsubmit={(e) => {
						e.preventDefault();
						void addTask();
					}}
					novalidate
				>
					<input class="input" type="text" aria-label="New task" placeholder={tasks.length === 0 ? 'Split it: first task' : 'New task'} maxlength="120" bind:value={taskName} bind:this={taskInput} />
					<button type="submit" class="btn quiet" aria-disabled={mutator.busy ? 'true' : undefined}>Add task</button>
				</form>
			{/if}
		</section>
	{/if}

	{#if earlier.length > 0}
		<details>
			<summary>Earlier date changes <span class="num">{earlier.length}</span></summary>
			<ul class="plain">
				{#each earlier as c (c.id)}
					<li data-testid="date-change">
						<p>Asked to {askedFor(c)}</p>
						<p class="muted">“{c.reason}” {c.requested_by ? `by ${c.requested_by.name} ` : ''}on {formatInstant(c.requested_at)}</p>
						<p class="muted">{answered(c)}</p>
						{#if c.on_behalf}<p class="muted">Note for the record: “{c.on_behalf.note}”</p>{/if}
						{#if c.decision_note}<p class="muted">The client's note: “{c.decision_note}”</p>{/if}
					</li>
				{/each}
			</ul>
		</details>
	{/if}

	{#if canEdit && !isDelivery && (!locked || (canRequest && !pending && !planSent))}
		<div class="acts end">
			{#if locked}
				<button type="button" class="btn quiet small" onclick={() => onrequest('make_internal')}>Ask to make it internal</button>
			{/if}
			<button type="button" class="btn quiet small" onclick={() => (locked ? onrequest('remove') : onremove())}>{locked ? 'Ask to remove' : 'Remove'}</button>
		</div>
	{/if}
</article>

<style>
	article {
		display: grid;
		gap: var(--space-5);
	}
	article p {
		margin: 0;
	}
	form {
		display: grid;
		gap: var(--space-3);
	}
	.two {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: var(--space-3);
	}
	/* The container owns the gap. */
	form :global(.fld + .fld) {
		margin: 0;
	}
	.pending {
		display: grid;
		gap: var(--space-2);
		color: var(--client);
	}
	.agreed {
		display: grid;
		gap: var(--space-2);
	}
	.acts {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	/* In line with the fields above (round 5, ui S6: it stood 8 px out). */
	.end {
		border-top: 1px solid var(--border);
		padding-top: var(--space-3);
	}
	/* Muted words; not \`.small\`, which also hit the kit's \`.btn.small\` (Remove read greyed). */
	.muted {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.warn {
		color: var(--warning);
	}
	dl {
		margin: 0;
		border-top: 1px solid var(--border);
	}
	dl > div {
		display: grid;
		grid-template-columns: 5.5rem minmax(0, 1fr);
		align-items: center;
		min-height: var(--hit);
		border-bottom: 1px solid var(--border);
		padding: var(--space-1) 0;
	}
	dt {
		font: var(--t-label);
		color: var(--text-2);
	}
	dd {
		margin: 0;
		min-width: 0;
		color: var(--text-strong);
	}
	h3 {
		margin: 0 0 var(--space-1);
		font: var(--t-label);
		color: var(--text-2);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
		border-top: 1px solid var(--border);
	}
	li {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--space-2);
		padding: var(--space-1) 0;
		border-bottom: 1px solid var(--border);
	}
	.task {
		flex: 1;
		min-width: 0;
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		gap: 0 var(--space-3);
	}
	.strong {
		grid-column: 1 / -1;
		color: var(--text-strong);
	}
	.plain li {
		display: grid;
		gap: 0;
	}
	.add {
		grid-template-columns: minmax(0, 1fr) auto;
		margin-top: var(--space-3);
	}
	summary {
		display: flex;
		align-items: center;
		gap: 6px;
		min-height: var(--hit);
		font: var(--t-label);
		color: var(--text-2);
		cursor: pointer;
	}
	summary:hover {
		color: var(--text-strong);
	}
</style>
