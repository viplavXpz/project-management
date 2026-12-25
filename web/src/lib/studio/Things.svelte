<!--
	Rows of things to do, on the studio home and in a project's "Now": one sentence, one quiet line,
	and the one button that does it here (assign, answer, ask for a date, remind); the other actions
	of the row wait in its "⋯" menu (Copy message always there). Row buttons are never orange. Every
	row keeps its own error beside it. Inside a `List` (`inList`) it draws only the rows.
-->
<script lang="ts">
	import { page } from '$app/state';
	import { sendJson } from '$lib/api/client';
	import { projectCaps } from '$lib/project/versions';
	import ClientSaid from '$lib/said/ClientSaid.svelte';
	import type { Subject } from '$lib/said/said';
	import ActionButton from '$lib/ui/ActionButton.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import OverflowMenu from '$lib/ui/OverflowMenu.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import DayBar from '$lib/ui/DayBar.svelte';
	import AssignDialog from './AssignDialog.svelte';
	import ExtraRoundDialog from './ExtraRoundDialog.svelte';
	import NewDateDialog, { type NewDate } from './NewDateDialog.svelte';
	import NoteDialog from './NoteDialog.svelte';
	import { messageFor } from './message';
	import { sendPlan } from './send-plan';
	import { loadTwinStarts, twinName } from './twins';
	import { actionLabel, lateText, rowActions, subjectOf, thingFacts, thingSentence, thingTitle, thingTone, thingToneWord, thingWhere, withHeadings, groupByKind, type HomeAction, type Thing } from './things';

	let { label, rows, today, inList = false, showProject = true, limit, waiting = [], planHere, readOnly = false, lead = false, headings = false, onassign, ondates, testid }: {
		/** Names the list. */
		label: string;
		rows: Thing[];
		today: string;
		/** The rows go inside a `List` (which draws the box and the `ul`). */
		inList?: boolean;
		/** The project as a link in each row (the home). */
		showProject?: boolean;
		/** At most this many at first; the rest behind one button. */
		limit?: number;
		/** What waits on the clients: the copied message of an invited person is about that. */
		waiting?: Thing[];
		/** On the project page "Send the plan" is below the plan itself: take the person there. */
		planHere?: () => void;
		/** A preview: rows without buttons. */
		readOnly?: boolean;
		/** The first row is what to do now: its button is the page's main one. */
		lead?: boolean;
		/** A short heading over each run of rows of one kind ("Plans to send"), when the list is long and mixed. */
		headings?: boolean;
		/** On the project page: the milestone's people and dates are fields on the same page. */
		onassign?: (t: Thing) => void;
		ondates?: (t: Thing) => void;
		testid?: string;
	} = $props();

	const mutator = useMutator();
	let all = $state(false);
	// UX 10.2: with headings, one group per kind (never "Comments to assign" twice).
	const ordered = $derived(headings ? groupByKind(rows) : rows);
	const shown = $derived(limit && !all ? ordered.slice(0, limit) : ordered);
	const laid = $derived(withHeadings(shown, headings ? 4 : Infinity));
	const waitingKeys = $derived(new Set(waiting.map((w) => w.key)));
	// Two projects with one name: each row says when its project was started (UI audit, round 2, 26).
	let starts = $state<Record<string, string>>({});
	$effect(() => {
		if (showProject && rows.some((t) => t.project_id)) void loadTwinStarts().then((s) => (starts = s));
	});
	const named = (t: Thing): Thing =>
		t.project_id && t.project_name && starts[t.project_id] ? { ...t, project_name: twinName(t.project_name, starts[t.project_id], today) } : t;

	let assigning = $state<Thing | null>(null);
	let extra = $state<Thing | null>(null);
	let newDate = $state<NewDate | null>(null);
	let reason = $state<{ id: string; name: string } | null>(null);
	let said = $state(false);
	let saidAbout = $state<{ projectId: string; subject: Subject | null }>({ projectId: '', subject: null });
	let problems = $state<Record<string, string>>({});

	// The project's own rights (D1, D2), as the server decides them; a row with no project: the role's.
	const has = (project: string | null | undefined, cap: string) =>
		projectCaps(page.data.me as { studio_caps?: string[]; project_caps?: Record<string, string[]> } | undefined, project).has(cap);

	/** Where a row's sentence leads: the thing itself. */
	function hrefOf(t: Thing): string {
		if (t.kind === 'double_booking') return scheduleHref(t);
		const base = `/projects/${t.project_id}`;
		if (t.actions.includes('release_final')) return `${base}/files#finals`;
		if (['unassigned_feedback', 'extra_round', 'version_ready_to_share', 'review'].includes(t.kind) && t.version_id) return `${base}/versions/${t.version_id}`;
		if (['plan_not_sent', 'plan_question', 'confirm_plan'].includes(t.kind)) return `${base}#plan`;
		if (t.kind === 'decide_date_change') return `${base}#change-${t.request_id}`;
		return t.milestone_id ? `${base}?open=${t.milestone_id}` : base;
	}
	function scheduleHref(t: Thing): string {
		const clash = t.person_id && t.from ? `&clash=${t.person_id}~${t.from}` : '';
		return `/schedule?view=person&from=${t.from && t.from > today ? t.from : today}${clash}`;
	}
	/** Actions that are links: the work itself is on that page. */
	function linkOf(a: HomeAction, t: Thing): string | undefined {
		if (a === 'share_version' || a === 'release_final') return hrefOf(t);
		if (a === 'fix_double_booking') return scheduleHref(t);
		// 0127: the project page's delay banner works the move out.
		if (a === 'move_dates') return `/projects/${t.project_id}#delays`;
		// UX 10.5: the milestone's panel, where its people are chosen.
		if (a === 'assign_people' && !onassign) return `/projects/${t.project_id}?open=${t.milestone_id}`;
		if (a === 'send_plan' && t.dates_to_set && showProject) return `/projects/${t.project_id}#plan`;
		return undefined;
	}

	async function run(t: Thing, call: () => Promise<Response>, done: string, options: { undo?: () => Promise<Response>; confirmed?: boolean } = {}) {
		problems[t.key] = '';
		const result = await mutator.run(call, { done, undo: options.undo });
		problems[t.key] = messageOf(result, { confirmed: options.confirmed });
	}

	const capital = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

	async function copy(t: Thing) {
		try {
			await navigator.clipboard.writeText(messageFor(t, location.origin, today, waiting));
			toast('Message copied. Paste it in WhatsApp');
		} catch {
			problems[t.key] = 'This browser does not allow copying. Open the thing and copy its address.';
		}
	}

	/** A waiting row's button when it has no work of its own: chase the client, or add the person who can answer. */
	function waitingPrimary(t: Thing, split: { shown: HomeAction | null; more: HomeAction[] }): { label: string; action?: HomeAction; href?: string } | null {
		if (readOnly || split.shown || !waitingKeys.has(t.key)) return null;
		if (t.client_can_answer === false && t.project_id && has(t.project_id, 'client.invite')) return { label: 'Add a client contact', href: `/projects/${t.project_id}/people` };
		return t.actions.includes('copy_message') ? { label: 'Copy a reminder', action: 'copy_message' } : null;
	}

	async function act(a: HomeAction, t: Thing) {
		const base = `/api/projects/${t.project_id}`;
		switch (a) {
			case 'record_answer':
				saidAbout = { projectId: t.project_id!, subject: subjectOf(t) };
				said = true;
				return;
			case 'assign_comments':
				assigning = t;
				return;
			case 'decide_extra_round':
				extra = t;
				return;
			case 'write_reason':
				reason = { id: t.project_id!, name: t.project_name! };
				return;
			case 'copy_message':
				return copy(t);
			case 'assign_people':
				return onassign?.(t);
			case 'set_date':
				return ondates?.(t);
			case 'ask_new_date': {
				const d = t.new_date;
				if (!d) return;
				newDate = {
					projectId: t.project_id!,
					milestoneId: d.milestone_id,
					name: d.milestone_name,
					agreed: d.agreed_date,
					to: d.suggested_date,
					reason: t.kind === 'client_late' ? `The feedback on ${t.milestone_name} came ${t.overdue_days === 1 ? '1 day' : `${t.overdue_days} days`} later than planned` : '',
					nobodyCanAnswer: t.client_can_answer === false
				};
				return;
			}
			case 'settle_delay':
				return run(t, () => sendJson(fetch, 'POST', `${base}/delay-flags/${t.flag_id}/settle`), 'The dates stay as they are');
			case 'answer_plan_question':
				return run(t, () => sendJson(fetch, 'POST', `${base}/plan/questions/${t.question_id}/answered`), 'Marked as answered');
			case 'resend_invitation': {
				const people = t.invited ?? [];
				return run(
					t,
					async () => {
						let last = new Response(null, { status: 204 });
						for (const p of people) {
							last = await sendJson(fetch, 'POST', `/api/admin/invitations/${p.invitation_id}/resend`);
							if (!last.ok) return last;
						}
						return last;
					},
					`Invitation sent again to ${people.map((p) => p.name).join(' and ')}`
				);
			}
			case 'send_plan': {
				if (planHere) return planHere();
				const out = await sendPlan({
					projectId: t.project_id!,
					mutator,
					canInvite: has(t.project_id, 'client.invite'),
					canRecord: has(t.project_id, 'client_decision.record')
				});
				problems[t.key] = out.message;
				return;
			}
			case 'archive_project': {
				const ok = await confirmAction({
					title: `Archive ${t.project_name}?`,
					body: 'It leaves the list (you can still open it and bring it back later). Nothing is deleted.',
					confirmLabel: 'Archive project'
				});
				if (!ok) return;
				return run(t, () => sendJson(fetch, 'POST', `${base}/archive`), `${t.project_name} archived`, {
					undo: () => sendJson(fetch, 'POST', `${base}/unarchive`),
					confirmed: true
				});
			}
		}
	}
</script>

{#snippet items()}
	{#each laid as entry, i (('heading' in entry ? 'h:' + entry.heading + i : 'r:' + entry.row.key))}
		{#if 'heading' in entry}
			<li class="kind" data-testid="kind-heading"><h3>{entry.heading}</h3><span class="kind-count">{entry.count}</span></li>
		{:else}
			{@const t = entry.row}
			{@const facts = thingFacts(t, today)}
			{@const late = lateText(t)}
			{@const sentence = thingSentence(t, today)}
			{@const title = thingTitle(named(t), today, showProject)}
			{@const where = thingWhere(named(t), showProject)}
			{@const split0 = rowActions(readOnly ? [] : t.actions)}
			{@const primary = waitingPrimary(t, split0)}
			{@const split = primary?.action ? { shown: null, more: split0.more.filter((x) => x !== primary.action) } : split0}
			{@const more = split.more}
			<li class="row" class:has-menu={more.length > 0} data-testid="thing" data-kind={t.kind}>
				<div class="name">
					<span class="dot {thingTone(t, waitingKeys)}" title={thingToneWord(t, waitingKeys)}></span><span class="sr-only">{thingToneWord(t, waitingKeys)}: </span>
					<a class="what" href={hrefOf(t)}>{title}</a>
				</div>
				<div class="detail">
					{#if where}<p class="where" data-testid="thing-where">{where}</p>{/if}
					<p class="facts">
						<span>{capital(facts.join(', '))}</span>
						{#if late}<Status kind="late" text={late} />{/if}
					</p>
					{#if t.urgency}<div class="bar"><DayBar urgency={t.urgency} {today} size="mini" cost={false} /></div>{/if}
				</div>
				{#if split.shown || primary}
					{@const a = split.shown}
					{@const href = a ? linkOf(a, t) : primary?.href}
					{@const text = a ? actionLabel(a, t) : primary!.label}
					<div class="action">
						<ActionButton
							look={lead && i === 0 ? 'main' : 'quiet'}
							class="small"
							action={{
								label: text,
								name: `${text}${t.project_name ? `, ${t.project_name}` : ''}`,
								href,
								onclick: () => void act((a ?? primary!.action)!, t),
								busy: href ? false : mutator.busy
							}}
						/>
					</div>
				{/if}
				{#if more.length > 0}
					<div class="menu">
						<OverflowMenu
							label="More for {sentence}"
							items={more.map((x) => ({ label: actionLabel(x, t), href: linkOf(x, t), onselect: () => void act(x, t), disabled: mutator.busy }))}
						/>
					</div>
				{/if}
				{#if problems[t.key]}<div class="problem"><FormMessage message={problems[t.key]} /></div>{/if}
			</li>
		{/if}
	{/each}
	{#if shown.length < rows.length}
		<li class="more-row"><button type="button" class="btn text more" onclick={() => (all = true)}>Show {rows.length - shown.length} more</button></li>
	{/if}
{/snippet}

{#if inList}
	{@render items()}
{:else}
	<!-- The role is written out: Safari drops it from a list without bullets. -->
	<!-- svelte-ignore a11y_no_redundant_roles -->
	<ul role="list" aria-label={label} data-testid={testid}>
		{@render items()}
	</ul>
{/if}

<AssignDialog thing={assigning} onclose={() => (assigning = null)} />
<ExtraRoundDialog thing={extra} onclose={() => (extra = null)} />
<NewDateDialog request={newDate} onclose={() => (newDate = null)} />
<NoteDialog project={reason} late onclose={() => (reason = null)} />
<ClientSaid bind:open={said} projectId={saidAbout.projectId} subject={saidAbout.subject} />

<style>
	/* A heading over a run of rows of one kind. */
	.kind {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 32px;
		padding: var(--space-1) var(--space-4);
		background: var(--surface-2);
		border-bottom: 1px solid var(--border);
	}
	.kind h3 {
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.kind-count {
		font: var(--t-tiny);
		color: var(--text-2);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.row {
		position: relative;
		display: grid;
		/* Every row has the same columns (each row is its own grid): a fixed one for the button and
		   room for "⋯" even when a row has none, so the detail starts at the same place on every row.
		   Wide enough for the longest one-line button, "Record the client's answer" (review 4.1). */
		grid-template-columns: minmax(0, 1.3fr) minmax(0, 1.6fr) 14rem var(--hit);
		align-items: center;
		gap: 0 var(--space-4);
		min-height: var(--row);
		padding: var(--space-3) var(--space-4);
		border-bottom: 1px solid var(--border);
		transition: background-color var(--fast);
	}
	.row:hover {
		background: var(--surface-2);
	}
	.name {
		display: flex;
		align-items: baseline;
		gap: var(--space-2);
		min-width: 0;
		hyphens: manual;
		overflow-wrap: anywhere;
	}
	.dot {
		flex: none;
		align-self: center;
		width: 8px;
		height: 8px;
		border-radius: 50%;
	}
	.dot.red {
		background: var(--danger);
	}
	.dot.orange {
		background: var(--tone-orange);
	}
	.dot.blue {
		background: var(--client);
	}
	.what {
		font: var(--t-strong);
		color: var(--text-strong);
		text-decoration: none;
	}
	/* The whole row is the target; the project link, the button and the menu lie above it. */
	.what::after {
		content: '';
		position: absolute;
		inset: 0;
	}
	.what:focus-visible {
		outline: none;
	}
	.what:focus-visible::after {
		outline: 2px solid var(--focus);
		outline-offset: -2px;
	}
	.detail {
		min-width: 0;
		hyphens: manual;
		overflow-wrap: anywhere;
	}
	.facts {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.bar {
		margin: var(--space-1) 0 0;
	}
	/* The project and the client of a client's step, above its facts. */
	.where {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text);
	}
	.action,
	.menu {
		position: relative;
		z-index: 1;
	}
	.action {
		justify-self: end;
		max-width: 100%;
	}
	/* A row's button is one line, never two (review 4.1). */
	.action :global(.btn) {
		white-space: nowrap;
	}
	.problem {
		grid-column: 1 / -1;
		position: relative;
		z-index: 1;
	}
	.more-row {
		padding: 0 var(--space-4);
		list-style: none;
	}
	.more {
		padding: 0;
	}
	@media (max-width: 767px) {
		.row,
		.row.has-menu {
			grid-template-columns: minmax(0, 1fr) var(--hit);
			grid-template-areas: 'name menu' 'detail detail' 'action action';
			gap: 0 var(--space-3);
			padding: var(--space-3);
		}
		.row:not(.has-menu) {
			grid-template-columns: minmax(0, 1fr);
			grid-template-areas: 'name' 'detail' 'action';
		}
		.name {
			grid-area: name;
		}
		.detail {
			grid-area: detail;
		}
		.action {
			grid-area: action;
			justify-self: stretch;
		}
		.action :global(.btn) {
			width: 100%;
			margin-top: var(--space-2);
		}
		.menu {
			grid-area: menu;
		}
	}
</style>
