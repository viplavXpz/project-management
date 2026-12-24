<!--
	One milestone of the plan. Open ones, on a laptop, are Create's fields: each saves by itself, with
	Undo. On a phone, and for a finished milestone or a reader who may not edit, it is a few short
	lines and its name opens the side panel. Under it: its newest version, when there is one.

	A field being typed in is never wiped by a reload of the page, and a refusal stays until the next
	change of the row.
-->
<script lang="ts">
	import { onDestroy, untrack } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import { KIND_LABEL, rowDay } from '$lib/format';
	import MilestoneFields from '$lib/plan/MilestoneFields.svelte';
	import type { DateChange, Person, StudioMilestone } from '$lib/project/types';
	import { goingText, stillGoing } from '$lib/review/share-rules';
	import AddFiles from '$lib/upload/AddFiles.svelte';
	import OverflowMenu from '$lib/ui/OverflowMenu.svelte';
	import type { createQueue } from '$lib/ui/queue';
	import type { DayRange, MenuEntry, Option } from '$lib/ui/types';
	import { finishedLine, nobodyOn, reviewFacts, versionTitle, workLine, type Row } from './milestones';
	import { namesFromTasks, peopleOptions, savePeople } from './people-on';
	import { askPlanChange, changesPlan } from './plan-change';
	import { createRowSave } from './row-save.svelte';
	import StatusCell from './StatusCell.svelte';

	const KINDS: Option[] = [
		{ value: 'review', label: 'Review' },
		{ value: 'internal', label: 'Internal' }
	];

	let { milestone, row, projectId, client, people, today, planStatus, held, now, can, phone, pending, queue, selected, menu, onopen, ontyped, onlater, onundo }: {
		milestone: StudioMilestone;
		row: Row;
		projectId: string;
		client: string;
		people: Person[];
		today: string;
		planStatus: string;
		/** The project is on hold: nothing is late. */
		held: boolean;
		/** The clock of a share's waiting time. */
		now: number;
		/** None of it in a preview or an archived project. */
		can: { edit: boolean; assign: boolean; status: boolean; add: boolean; view: boolean; undo: boolean };
		/** null until the page runs: both looks are drawn and CSS hides one. */
		phone: boolean | null;
		/** A change that waits for the client. */
		pending: DateChange | undefined;
		/** The plan's changes go out one after another. */
		queue: ReturnType<typeof createQueue>;
		selected: boolean;
		menu: (o: { open?: () => void; addVersion?: () => void }) => MenuEntry[];
		onopen: () => void;
		/** The name holds text that is not saved yet, or no longer. */
		ontyped: (on: boolean) => void;
		/** A new end after the agreed day: the question to the client. */
		onlater: (to: string) => void;
		onundo: (versionId: string) => void;
	} = $props();

	const m = $derived(milestone);
	const url = $derived(`/api/projects/${projectId}/milestones/${m.id}`);
	const saver = untrack(() => createRowSave(queue));
	const done = $derived(m.status === 'done');
	const delivery = $derived(m.kind === 'delivery');
	const tasks = $derived((m.tasks ?? []).length);
	/** The fields; a finished one is changed in its side panel. */
	const fields = $derived((can.edit || can.assign) && !done);
	const kindWord = $derived(KIND_LABEL[m.kind as keyof typeof KIND_LABEL] ?? m.kind);
	const shown = $derived(m.kind !== 'internal');

	// ---- the name: saved on Enter and on leaving the field, never per key
	let typed = $state(untrack(() => milestone.name));
	let base = untrack(() => milestone.name);
	let sending = '';
	$effect.pre(() => {
		const name = milestone.name;
		untrack(() => {
			// Untouched: it follows the page. Typed in: the text stays.
			if (typed === base) typed = name;
			base = name;
		});
	});
	const unsavedName = $derived(typed.trim() !== milestone.name);
	$effect(() => {
		const on = unsavedName;
		untrack(() => ontyped(on));
	});
	onDestroy(() => ontyped(false));
	async function saveName() {
		const next = typed.trim();
		if (!next) {
			typed = m.name;
			saver.say('A milestone needs a name. The old one is kept.');
			return;
		}
		if (next === m.name) typed = m.name;
		if (next === m.name || next === sending) return;
		typed = sending = next;
		const change = { what: 'edit' as const, shown };
		const out = await saver.save('name', next, m.name, {
			send: async (name) => ((await askPlanChange(planStatus, change)) ? sendJson(fetch, 'PATCH', url, { name }) : null),
			done: (name) => `Renamed to ${name}`,
			undo: !changesPlan(planStatus, change),
			refused: (reason, name) => `“${name}” was not saved. ${reason}`
		});
		if (sending === next) sending = '';
		if (out !== 'ok' && typed.trim() === next) typed = m.name;
	}
	function nameKey(e: KeyboardEvent) {
		if (e.isComposing) return;
		if (e.key === 'Enter') {
			e.preventDefault();
			void saveName();
		} else if (e.key === 'Escape' && typed !== m.name) {
			// The old name back; an open panel stays open.
			e.preventDefault();
			e.stopPropagation();
			typed = m.name;
		}
	}

	// ---- kind, dates, people: saved as they are chosen
	function saveKind(kind: string) {
		if (kind === m.kind) return;
		const facing = kind !== 'internal';
		const change = { what: 'edit' as const, shown: shown || facing, joins: shown !== facing };
		void saver.save('kind', kind, m.kind as string, {
			send: async (k) => ((await askPlanChange(planStatus, change)) ? sendJson(fetch, 'PATCH', url, { kind: k }) : null),
			done: 'Kind saved',
			undo: !changesPlan(planStatus, change)
		});
	}

	// The dates this row stands on: the page's, or the ones just saved while it is still loading. New
	// dates carry them, so a colleague's change is never overwritten (`milestone_changed`).
	let stands = $state<DayRange>({ start: '', end: '' });
	$effect.pre(() => {
		stands = { start: milestone.planned_start, end: milestone.planned_end };
	});
	const dates = $derived(saver.now<DayRange>('dates', { start: m.planned_start, end: m.planned_end }));
	const datesText = $derived(dates.start === dates.end ? rowDay(dates.start, today) : `${rowDay(dates.start, today)} to ${rowDay(dates.end, today)}`);
	function saveDates(next: DayRange) {
		if (next.start === dates.start && next.end === dates.end) return;
		if (m.agreed_date && next.end > m.agreed_date) return onlater(next.end);
		const change = { what: 'edit' as const, shown };
		void saver.save('dates', { ...next }, { ...dates }, {
			send: async (v) => {
				if (!(await askPlanChange(planStatus, change))) return null;
				const res = await sendJson(fetch, 'PATCH', url, {
					planned_start: v.start,
					planned_end: v.end,
					expected: { planned_start: stands.start, planned_end: stands.end }
				});
				if (res.ok) stands = { ...v };
				return res;
			},
			done: 'Dates saved',
			undo: !changesPlan(planStatus, change)
		});
	}
	/** The template's dates as the real ones. */
	function keepDates() {
		const now = { start: m.planned_start, end: m.planned_end };
		void saver.save('dates', now, now, {
			send: (v) => sendJson(fetch, 'PATCH', url, { planned_start: v.start, planned_end: v.end }),
			done: 'Dates kept.',
			undo: false
		});
	}

	const options = $derived(peopleOptions(m, people));
	const ids = $derived(saver.now<string[]>('people', (m.assignees ?? []).map((a) => a.user_id)));
	const names = $derived(
		tasks > 0
			? namesFromTasks(m).join(', ')
			: ids.map((id) => options.find((o) => o.value === id)?.label ?? '').filter(Boolean).join(', ')
	);
	/** A reader who is not given the list of people reads the names as they are. */
	const readNames = $derived(tasks > 0 || people.length > 0 ? names : (m.assignees ?? []).map((a) => a.name).join(', '));
	const nobody = $derived(!delivery && !done && nobodyOn(m) && ids.length === 0);
	function savePeopleOn(next: string[]) {
		if ([...next].sort().join() === [...ids].sort().join()) return;
		void saver.save('people', next, [...ids], { send: (v) => savePeople(projectId, m.id, v), done: 'People saved', undo: true });
	}

	// ---- the line under it
	const work = $derived(can.view ? workLine(row, can.add) : null);
	const v = $derived(row.latest_version);
	const going = $derived(!!v?.share_due_at && stillGoing(v.share_due_at, now));
	const facts = $derived(reviewFacts(row, today, held));
	const mayAdd = $derived(can.add && !delivery && !done);
	const addButton = $derived(mayAdd && (work === 'version' || work === 'none_yet'));
	let adder = $state<ReturnType<typeof AddFiles>>();
	const items = $derived(menu({ open: fields ? onopen : undefined, addVersion: mayAdd && !addButton ? () => adder?.choose() : undefined }));
</script>

{#snippet more()}{#if items.length > 0}<OverflowMenu label="More for {m.name}" {items} />{/if}{/snippet}
{#snippet underDates()}
	{#if m.dates_placeholder && !done}
		<span class="warn"
			>Template dates{#if can.edit}{' '}<button type="button" class="link" onclick={keepDates}>Keep these dates<span class="sr-only"> for {m.name}</span></button>{/if}</span
		>
	{/if}
	<!-- The same day as the end above it is not written out twice. -->
	{#if m.agreed_date && !done}<span class="dim">Agreed with the client <span class:sr-only={m.agreed_date === m.planned_end}>{rowDay(m.agreed_date, today)}</span></span>{/if}
	{#if pending}
		<span class="asked"
			>{pending.kind === 'move'
				? `Move to ${rowDay(pending.to_date, today)}: waiting for the client`
				: pending.kind === 'remove'
					? 'Take it off: waiting for the client'
					: 'Make it internal: waiting for the client'}</span
		>
	{/if}
{/snippet}

<li id="milestone-{m.id}" class="pr" class:selected data-testid="milestone" data-name={m.name}>
	{#if pending}<span class="anchor" id="change-{pending.id}"></span>{/if}
	{#if fields && phone !== true}
		<div class="cells fields" class:until={phone === null}>
			<MilestoneFields
				label={m.name}
				name={typed}
				kind={saver.now<string>('kind', m.kind)}
				kinds={delivery || !!m.agreed_date || !can.edit ? null : KINDS}
				quietKind
				guides
				disabled={!can.edit}
				dates={can.edit ? dates : null}
				{datesText}
				{underDates}
				people={can.assign && tasks === 0 ? ids : null}
				peopleText={names}
				{options}
				pick="list"
				onname={(text) => (typed = text)}
				onnamekey={nameKey}
				onnamedone={() => void saveName()}
				onkind={saveKind}
				ondates={saveDates}
				onpeople={savePeopleOn}
			>
				{#snippet kindNote()}<span class="kind-word">{kindWord}</span>{/snippet}
				{#snippet underName()}
					<button type="button" class="link" aria-expanded={selected} data-testid="open-milestone" onclick={onopen}
						>{tasks > 0 ? `${tasks} ${tasks === 1 ? 'task' : 'tasks'} and details` : 'Tasks and details'}<span class="sr-only"> of {m.name}</span></button
					>
				{/snippet}
				{#snippet datesNote()}<span>{datesText}</span>{/snippet}
				{#snippet peopleNote()}<span>{readNames || (tasks > 0 ? 'Not assigned' : '')}</span>{/snippet}
				{#snippet underPeople()}
					{#if tasks > 0}<span class="dim">From its tasks</span>{/if}
					{#if nobody}<span class="warn">Nobody on it yet</span>{/if}
				{/snippet}
			</MilestoneFields>
			<div class="status">
				<StatusCell milestone={m} {row} {projectId} canEdit={can.status} {held} />
				{#if tasks > 0}<span class="dim">Done when its tasks are</span>{/if}
			</div>
			<div class="menu">{@render more()}</div>
		</div>
	{/if}
	{#if !fields || phone !== false}
		<div class="cells line" class:until={fields && phone === null}>
			<div class="name"><button type="button" aria-expanded={selected} data-testid="open-milestone" onclick={onopen}>{m.name}</button></div>
			<div class="sub">
				<span class="kind">{kindWord}</span>
				{#if done && can.view && v}
					<a href={v.is_final ? `/projects/${projectId}/files#finals` : `/projects/${projectId}/versions/${v.id}`}
						>{v.is_final ? 'Final files' : v.client_number ? `Version ${v.client_number}` : `Draft ${v.number}`}<span class="sr-only"> of {m.name}</span></a
					>
				{/if}
			</div>
			<div class="who" data-guide={fields && phone ? 'assign' : undefined}><span class="kind">{kindWord}{readNames || nobody ? ' · ' : ''}</span>{#if readNames}<span>{readNames}</span>{:else if nobody}<span class="warn">Nobody on it yet</span>{/if}</div>
			<div class="dates" data-guide={fields && phone ? 'milestone-dates' : undefined}><span>{datesText}</span>{@render underDates()}</div>
			<div class="status">
				<StatusCell milestone={m} {row} {projectId} canEdit={can.status && phone === false} {held} />
				{#if finishedLine(row, today)}<span class="dim">{finishedLine(row, today)}</span>{/if}
			</div>
			<div class="menu">{@render more()}</div>
		</div>
	{/if}

	{#if work || mayAdd}
		<!-- One AddFiles with and without its button, so files on their way stay on their way. -->
		<div class="work" class:bare={!work} data-testid={work ? 'milestone-work' : undefined} role={work ? 'group' : undefined} aria-label={work ? `Work on ${m.name}` : undefined}>
			{#if work === 'version' && v}
				<p>
					<strong>{versionTitle(row, today)}</strong>
					{#if going}
						<span data-testid="share-hold">{goingText(v.share_due_at!, now, client, false)}</span>
						{#if v.share_undo && can.undo}<button type="button" class="btn text small" data-testid="undo-share" onclick={() => onundo(v.id)}>Undo<span class="sr-only"> sharing {m.name}</span></button>{/if}
					{:else if facts.length > 0}<span>{facts.join(', ')}</span>{/if}
				</p>
				<a class="btn quiet small" href="/projects/{projectId}/versions/{v.id}">{(row.comments?.open ?? 0) > 0 ? 'Open the comments' : 'Open the review'}<span class="sr-only"> of {m.name}</span></a>
			{:else if work === 'none_yet'}<p>No version yet</p>
			{:else if work === 'finals'}
				<p>{#if v}<strong>{versionTitle(row, today)}</strong>{:else}No final files yet{/if}</p>
				<a class="btn quiet small" href="/projects/{projectId}/files#finals">Final files</a>
			{/if}
			{#if mayAdd}<span class="add-link"><AddFiles bind:this={adder} project={projectId} milestoneId={m.id} milestoneName={m.name} label="Add a version" small bare={!addButton} /></span>{/if}
		</div>
	{/if}
	{#if saver.message}<p class="msg" role="alert">{saver.message}</p>{/if}
</li>

<style>
	.pr {
		position: relative;
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
		scroll-margin-top: calc(var(--top) + var(--space-4));
	}
	.pr:target {
		outline: 2px solid var(--focus);
		outline-offset: 2px;
	}
	.anchor {
		position: absolute;
		top: 0;
		scroll-margin-top: calc(var(--top) + var(--space-4));
	}
	.selected::before {
		content: '';
		position: absolute;
		inset: 0 auto 0 calc(-1 * var(--space-3));
		border-left: 2px solid var(--text-strong);
	}
	.cells {
		display: grid;
		grid-template-columns: var(--plan-columns);
		gap: var(--space-1) var(--space-4);
		align-items: start;
	}
	.fields :global(.name > input) {
		font: var(--t-strong);
	}
	/* The pill stands level with the fields beside it; as a button it has the fields' own height. */
	.fields > .status {
		padding-top: calc((var(--hit) - 22px) / 2);
	}
	.status :global(button.ui-pill) {
		margin-block: calc((22px - var(--hit)) / 2);
	}
	.status {
		display: grid;
		justify-items: start;
		gap: 2px;
		min-width: 0;
	}
	.menu {
		justify-self: end;
		position: relative;
		z-index: 1;
	}
	.kind-word {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit-s);
	}
	.dim,
	.warn,
	.asked,
	.msg {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.warn {
		color: var(--warning);
	}
	.asked {
		color: var(--client);
	}
	.msg {
		margin: var(--space-2) 0 0;
		color: var(--danger);
	}
	.link,
	.sub a {
		min-height: var(--hit-s);
		padding: 0;
		border: 0;
		background: none;
		color: var(--text-strong);
		font: var(--t-label);
		text-decoration: underline;
		text-decoration-color: var(--control-line);
		text-underline-offset: 4px;
		cursor: pointer;
	}
	.link:hover,
	.sub a:hover {
		text-decoration-color: currentColor;
	}

	/* ---- the short lines */
	.line {
		align-items: center;
		gap: 0 var(--space-4);
		grid-template-areas: 'name dates who status menu' 'sub dates who status menu';
	}
	.line > .name {
		grid-area: name;
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.line > .name button {
		min-height: 24px;
		padding: 0;
		border: 0;
		background: none;
		color: var(--text-strong);
		font: var(--t-strong);
		text-align: start;
		cursor: pointer;
	}
	/* The whole row opens it; what can be pressed in it lies above. */
	.line > .name button::after {
		content: '';
		position: absolute;
		inset: 0;
	}
	.line > .name button:focus-visible {
		outline: none;
	}
	.line > .name button:focus-visible::after {
		outline: 2px solid var(--focus);
		outline-offset: 2px;
	}
	.line > .name button:hover {
		text-decoration: underline;
		text-decoration-color: var(--control-line);
		text-underline-offset: 4px;
	}
	.line :global(:is(a, .link, .ui-pill)),
	.work :global(:is(a, button, li)) {
		position: relative;
		z-index: 1;
	}
	.sub {
		grid-area: sub;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0 var(--space-2);
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.sub a {
		/* Over the row's own press area, whole. */
		display: inline-flex;
		align-items: center;
	}
	/* On a phone the kind stands with the people, one line less. */
	.who > .kind {
		display: none;
	}
	.line > .dates {
		grid-area: dates;
		display: grid;
		justify-items: start;
	}
	.line > .who {
		grid-area: who;
		overflow-wrap: anywhere;
	}
	.line > .status {
		grid-area: status;
	}
	.line > .menu {
		grid-area: menu;
	}

	/* ---- its newest version */
	.work {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
		margin-top: var(--space-2);
		padding: var(--space-2) var(--space-2) var(--space-2) var(--space-3);
		border-radius: var(--radius-input);
		background: var(--surface-1);
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.work.bare {
		margin: 0;
		padding: 0;
		background: none;
	}
	.work p {
		flex: 1 1 14rem;
		margin: 0;
	}
	.work strong {
		margin-right: var(--space-2);
		font: var(--t-label);
		color: var(--text-strong);
	}
	/* The upload card under "Add a version" takes the line's whole width, not the button's (3.7). */
	.add-link {
		display: contents;
	}

	@media (max-width: 767px) {
		.fields.until {
			display: none;
		}
		.line {
			grid-template-columns: minmax(0, 1fr) fit-content(55%) var(--hit-icon);
			grid-template-areas: 'name status menu' 'sub status menu' 'who who who' 'dates dates dates';
			gap: 2px var(--space-2);
			align-items: start;
		}
		.line > .status {
			justify-items: end;
		}
		.line > .menu {
			margin-top: calc(-1 * var(--space-2));
		}
		.line > .dates {
			display: flex;
			flex-wrap: wrap;
			align-items: center;
			gap: 0 var(--space-2);
		}
		.line > :is(.who, .dates) {
			font: var(--t-label);
			font-weight: 400;
		}
		.sub > .kind {
			display: none;
		}
		.who > .kind {
			display: inline;
			color: var(--text-2);
		}
		/* Each button keeps its label on one line: side by side while both fit, else one under the
		   other at the full width ("Open the / comments" broke in two: UI audit 24 Dec, no. 21). */
		.work > :global(.btn),
		.work :global(.add-files:not(.busy)),
		.work :global(.add-files:not(.busy) > .btn) {
			flex: 1 1 auto;
			justify-self: stretch;
			white-space: nowrap;
		}
		.work p {
			flex-basis: 100%;
		}
		.link {
			min-height: var(--hit);
		}
	}
	@media (min-width: 768px) {
		.line.until {
			display: none;
		}
	}
	/* Less room (a tablet): the name and the status first, the dates and the people under them. */
	@container plan (max-width: 60rem) {
		@media (min-width: 768px) {
			.fields {
				grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) 10.5rem var(--hit-icon);
			}
			.fields > :global(.name) {
				grid-column: 1 / 3;
			}
			.fields > .status {
				grid-area: 1 / 3;
			}
			.fields > .menu {
				grid-area: 1 / 4;
			}
			.fields > :global(.dates) {
				grid-area: 2 / 1;
			}
			.fields > :global(.who) {
				grid-area: 2 / 2;
			}
			.line {
				grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) 10.5rem var(--hit-icon);
				grid-template-areas: 'name dates status menu' 'sub who status menu';
			}
		}
	}
</style>
