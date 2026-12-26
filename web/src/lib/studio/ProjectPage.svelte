<!--
	One project, for the studio: Create project carried on. On top, what to do now (or, before the plan
	goes out, what it still lacks); then the same parts as on Create: Plan, People at the client,
	Settings, Brief. A milestone is edited in its own row; its tasks and its past open in the one side
	panel, over the page. Rare things are in "..." (`project-menu.svelte.ts`).
-->
<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { afterNavigate, beforeNavigate, goto, invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import ProjectMedia from '$lib/admin/ProjectMedia.svelte';
	import { api } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
	import { rowDay } from '$lib/format';
	import { loadReach, loadSending, planTold } from '$lib/notify/sending';
	import { studioHead } from '$lib/project/head';
	import type { StudioMilestone } from '$lib/project/types';
	import ClientSaid from '$lib/said/ClientSaid.svelte';
	import type { Subject } from '$lib/said/said';
	import type { WorkView } from '$lib/work/types';
	import type { StudioProjectData } from '$lib/server/studio-project';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import SidePanel from '$lib/ui/SidePanel.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import { usePanel } from '$lib/ui/panel.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import BeforeSent from './BeforeSent.svelte';
	import BriefPart from './BriefPart.svelte';
	import ClientPeoplePart from './ClientPeoplePart.svelte';
	import type { Suggestion } from './delays';
	import DelaysBanner from './DelaysBanner.svelte';
	import DelaysPanel from './DelaysPanel.svelte';
	import { beforeSent, type BeforeAction } from './left-to-do';
	import { messageFor } from './message';
	import MilestonePanel from './MilestonePanel.svelte';
	import type { Row } from './milestones';
	import NewDateDialog from './NewDateDialog.svelte';
	import NoteDialog from './NoteDialog.svelte';
	import { nextWork, nowThings } from './now';
	import { createPlanActions } from './plan-actions.svelte';
	import PlanPart from './PlanPart.svelte';
	import { createProjectMenu, recordsInHeader, seesSettings } from './project-menu.svelte';
	import ProjectHead from './ProjectHead.svelte';
	import ReopenDialog from './ReopenDialog.svelte';
	import RoundsPanel from './RoundsPanel.svelte';
	import { sendPlan } from './send-plan';
	import SettingsPart, { opensSettings } from './SettingsPart.svelte';
	import Things from './Things.svelte';
	import { ago, rangeText, subjectOf, type Thing } from './things';

	let { data }: { data: StudioProjectData } = $props();

	const id = $derived(data.id);
	const overview = $derived(data.overview);
	const project = $derived(overview.project);
	const plan = $derived(data.plan);
	const milestones = $derived(data.milestones);
	const today = $derived(overview.today);
	const client = $derived(project.client_company_name);
	const has = (cap: string) => data.can.includes(cap);
	const mutator = useMutator();
	const open = $derived(!project.archived && !data.previewing);
	const rowOf = (m: StudioMilestone): Row => overview.milestones.find((r) => r.id === m.id) ?? ({ ...m } as unknown as Row);

	let ready = $state(false);
	const canRecord = $derived(has('client_decision.record') && open);
	const canEdit = $derived(has('milestone.edit') && open);
	const canRequest = $derived(has('date_change.request') && !project.archived);
	const canInvite = $derived(has('client.invite') && open);
	const delivered = $derived(project.stage === 'delivered');
	/** A freelancer (the only studio person with an end date) works on her own jobs only. */
	const myId = $derived<string>(page.data.me?.user_id ?? '');
	const freelancer = $derived(!!page.data.me?.access_ends_on);
	const settings = $derived(seesSettings(has));

	// ---- the one side panel, over the page
	let panelDirty = $state(false);
	const panel = usePanel({ dirty: () => panelDirty, refresh: true });
	const FORM = 'panel-form';
	const opened = $derived(milestones.find((m) => m.id === panel.id) ?? null);
	const titles: Record<string, string> = { delays: 'Client delays', rounds: 'Review rounds' };
	const key = $derived(panel.id && (opened || panel.id === 'rounds' || (panel.id === 'delays' && has('delay_flag.view'))) ? panel.id : null);
	$effect(() => {
		// Nothing typed survives a closed panel.
		if (!key) panelDirty = false;
	});

	// ---- the parts below
	let planPart = $state<ReturnType<typeof PlanPart>>();
	let peoplePart = $state<ReturnType<typeof ClientPeoplePart>>();
	let settingsPart = $state<ReturnType<typeof SettingsPart>>();
	let newDirty = $state(false);
	let peopleDirty = $state(false);
	let settingsDirty = $state(false);
	let briefDirty = $state(false);
	/** A milestone's name is being typed: leaving the field saves it, closing the tab would not. */
	let nameTyped = $state(false);
	/** The brief chosen on Create, still on its way. */
	let sending = $state('');

	// Old addresses: People is a page, and three panels are now Settings on this page.
	$effect(() => {
		if (panel.id === 'people') void goto(`/projects/${encodeURIComponent(id)}/people`, { replaceState: true });
		else if (opensSettings(panel.id)) {
			panel.close();
			void tick().then(() => settingsPart?.reveal());
		} else if (panel.id === 'new') {
			panel.close();
			planPart?.add();
		}
	});

	// ---- dialogs
	let said = $state(false);
	let saidAbout = $state<Subject | null>(null);
	function clientSaid(about: Subject | null = null) {
		saidAbout = about;
		said = true;
	}
	let note = $state<{ id: string; name: string } | null>(null);
	/** The same note, as the reason a step is late, with the day it is now expected. */
	let whyLate = $state<{ id: string; name: string } | null>(null);
	let pausing = $state(false);
	let resuming = $state(false);

	const actions = createPlanActions({
		data: () => data,
		mutator,
		onsaid: clientSaid,
		onremoved: (mid) => {
			if (panel.id !== mid) return;
			panelDirty = false;
			panel.close();
		}
	});

	// ---- the head, the same on every tab of the project
	const head = $derived(
		studioHead({ overview, plan, dateChanges: data.dateChanges, projectPeople: data.projectPeople, studioPeople: data.studioPeople, contact: data.contact })
	);
	const menu = createProjectMenu({
		id: () => id,
		head: () => head,
		can: has,
		previewing: () => data.previewing,
		mutator,
		onsaid: () => clientSaid(),
		onhold: () => (pausing = true),
		onresume: () => (resuming = true),
		onpanel: (k) => panel.open(k)
	});

	// ---- before the plan goes out
	// A delivered project too: more work after the delivery reopens its plan.
	const unsent = $derived(plan.plan_status === 'draft' && open);
	const maySend = $derived(has('plan.send') && open);
	const before = $derived(unsent && (canEdit || maySend));
	const sendHere = $derived(before && maySend && milestones.length > 0);
	const missing = $derived(
		before
			? beforeSent({
					milestones,
					client,
					clientPeople: data.projectPeople,
					today,
					can: { edit: canEdit, assign: has('task.assign'), invite: canInvite, record: canRecord }
				})
			: []
	);
	/** A sent plan that nobody at the client can answer in the portal. */
	const nobodyAnswers = $derived(plan.plan_status === 'sent' && canRecord && !!data.projectPeople && !data.projectPeople.has_confirmer);
	let told = $state('');
	let planMessage = $state('');
	// A refusal to send is about the plan as it was: any change to it clears the sentence. A live
	// reload that brings the same plan again is no change.
	const planAsItIs = $derived(JSON.stringify(data.milestones));
	$effect(() => {
		void planAsItIs;
		planMessage = '';
	});
	async function send() {
		planMessage = '';
		// A name or date on its way is part of what the client is asked: it is saved first.
		await planPart?.settled();
		const out = await sendPlan({ projectId: id, mutator, milestones, canInvite: has('client.invite'), canRecord });
		await tick();
		planMessage = out.message;
	}
	function act(a: BeforeAction, mid?: string) {
		if (a === 'add_milestone') planPart?.add();
		else if (a === 'add_person') addPerson();
		else if (mid) void (a === 'assign' ? planPart?.assign(mid) : planPart?.setDates(mid));
	}
	const addPerson = () => peoplePart?.add();

	// ---- "Now"
	// What waits on the client is shown to whoever can do something about it (record the answer, or
	// invite the client's people), not to a freelancer who can do neither.
	const waitingRows = $derived<Thing[]>(
		canRecord || has('client.invite') ? overview.waiting.map((t) => ({ ...t, actions: canRecord ? t.actions : t.actions.filter((a) => a !== 'record_answer') })) : []
	);
	// What puts the delivery at risk (an unanswered date move) comes first.
	const risky = $derived(project.health !== 'on_track' && project.health_reason?.code === 'date_change_waiting' ? waitingRows.find((t) => t.kind === 'decide_date_change') : undefined);
	const now = $derived(
		nowThings({
			project: { id, name: project.name },
			needsYou: overview.needs_you,
			waiting: waitingRows,
			risky,
			milestones,
			rows: overview.milestones,
			delays: data.delays,
			onHold: !!project.on_hold,
			before,
			delivered,
			can: { edit: canEdit, assign: has('task.assign') && open }
		})
	);
	const mine = $derived(freelancer && !project.archived ? nextWork(milestones, myId) : null);
	// Round 4 (7.4): a draft the reader was asked to check here is theirs to do now. Read from My work
	// (the checks are the reader's own) once per project, and again when a live hint says the
	// reader's work changed (a check asked, answered or taken back), not on every change of the
	// page's data (round 5, 7.5: each one read the whole of My work again).
	let checks = $state<WorkView['checks']>([]);
	const readsChecks = $derived(!project.archived && !data.previewing);
	$effect(() => {
		const pid = id;
		if (!readsChecks) {
			checks = [];
			return;
		}
		let gone = false;
		let seq = 0;
		const read = () => {
			const mine = ++seq;
			void api(fetch, '/api/me/work')
				.then(async (r) => (r.ok ? ((await r.json()) as WorkView) : null))
				.then((w) => {
					if (!gone && mine === seq && w) checks = (w.checks ?? []).filter((c) => c.project.id === pid);
				})
				.catch(() => {});
		};
		read();
		const off = onLive(['work'], (changes, reset) => {
			if (reset || changes.some((c) => c.p === null || c.p === pid)) read();
		});
		return () => {
			gone = true;
			off();
		};
	});
	const nextDate = $derived(freelancer ? undefined : milestones.find((m) => m.status !== 'done'));
	const movesDates = $derived(open && !!data.delays?.can_move && !!data.delays.suggestions.some((s) => !s.blocked));

	/** What "Now" would offer about the client's late answer, for the banner that says it. */
	async function copyMessage(t: Thing) {
		try {
			await navigator.clipboard.writeText(messageFor(t, location.origin, today, overview.waiting));
			toast('Message copied. Paste it in WhatsApp');
		} catch {
			toast('This browser does not allow copying. Open the version and copy its address.', 'error');
		}
	}
	function moreFor(s: Suggestion): MenuEntry[] {
		if (s.cause === 'studio_late') {
			const row = overview.needs_you.find((t) => t.kind === 'late_work' && t.milestone_id === s.milestone_id);
			return row?.actions.includes('write_reason') ? [{ label: 'Tell the client why it is late', onselect: () => (whyLate = { id, name: project.name }) }] : [];
		}
		const about = [...overview.needs_you, ...waitingRows].filter((t) => t.version_id === s.subject && (t.kind === 'client_late' || t.kind === 'review'));
		const review = about.find((t) => t.kind === 'review');
		const asks = about.find((t) => t.actions.includes('ask_new_date') && t.new_date);
		const m = asks && milestones.find((x) => x.id === asks.new_date!.milestone_id);
		return [
			...(m ? [{ label: 'Ask for a new date', onselect: () => actions.request(m, 'move', asks!.new_date!.suggested_date) }] : []),
			...(review?.actions.includes('record_answer') ? [{ label: "Record the client's answer", onselect: () => clientSaid(subjectOf(review)) }] : []),
			...(review?.actions.includes('copy_message') ? [{ label: 'Copy a reminder', onselect: () => void copyMessage(review) }] : [])
		];
	}

	// ---- links to this page
	onMount(() => {
		ready = true;
		void Promise.all([loadSending(), has('client.invite') && !data.previewing ? loadReach(id) : null]).then(([s, r]) => (told = planTold(s, r, has('client.invite'))));
		void followHash();
		const onhash = () => void followHash();
		window.addEventListener('hashchange', onhash);
		return () => window.removeEventListener('hashchange', onhash);
	});
	// A link to this page from this page (`#edit-plan` after "No" to the plan) fires no hashchange.
	afterNavigate((nav) => {
		if (nav.type !== 'enter' && nav.to?.url.hash) void followHash();
	});
	/** Links of messages, the schedule, the other tabs and old pages. */
	async function followHash() {
		const hash = location.hash.slice(1);
		const m = /^milestone-(.+)$/.exec(hash)?.[1];
		const change = /^change-(.+)$/.exec(hash)?.[1];
		const target = m ?? data.dateChanges.find((c) => c.id === change)?.milestone_id ?? null;
		if (target && milestones.some((x) => x.id === target)) {
			await planPart?.show(target);
			if (m && panel.id !== m) panel.open(m);
		} else if (hash === 'studio-note-editor' && open) note = { id, name: project.name };
		// UX 10.3: "No" to the plan, recorded from anywhere, lands on the plan's fields.
		else if (hash === 'edit-plan' && canEdit) {
			panel.close();
			await planPart?.startEditing();
		} else if (hash === 'client-said' && canRecord) clientSaid();
		else if (hash === 'hold' && data.delays?.can_pause && !data.delays.paused && open) pausing = true;
		else if (hash === 'resume' && data.delays?.can_pause && data.delays.resume && open) resuming = true;
	}

	// ---- typed text is never lost without a question (the side panel asks for its own)
	const typedHere = $derived(newDirty || peopleDirty || settingsDirty || briefDirty);
	let leaving = false;
	beforeNavigate((nav) => {
		if (leaving || nav.shallow) return;
		if (nav.willUnload && (typedHere || nameTyped)) return nav.cancel();
		if (!typedHere || panelDirty || !nav.to) return;
		const to = nav.to.url;
		nav.cancel();
		void confirmAction({
			title: 'Leave without saving?',
			body: 'What you typed on this page is not saved yet.',
			confirmLabel: 'Leave without saving',
			cancelLabel: 'Keep editing',
			danger: true
		}).then((ok) => {
			if (!ok) return;
			leaving = true;
			void goto(to).finally(() => (leaving = false));
		});
	});

	/** The panel's one Save, only when there is something to save. */
	const foot = $derived(opened && panelDirty && canEdit ? footMilestone : key === 'delays' && canRequest && open ? footDelay : undefined);
</script>

<ProjectHead {id} {head} menu={menu.items} message={menu.message} onsaid={canRecord && recordsInHeader(head) ? () => clientSaid() : undefined} />

<div class="parts">
	<div class="top">
		{#if project.archived}
			<div class="archived">
				<p>This project is archived: it is not in the list and takes no new work.</p>
				<ProjectMedia {project} />
			</div>
		{/if}

		{#if sending}<p class="dim" role="status" data-testid="brief-sending-top">{sending}</p>{/if}

		<DelaysBanner {id} {client} delays={data.delays} {today} readOnly={!open} main={movesDates && !sendHere} more={moreFor} bind:pausing bind:resuming />

		{#if delivered && !project.archived}
			<section class="delivered" aria-label="Delivered" data-testid="delivered">
				<h2>{head.deliveredOn ? `Delivered ${ago(head.deliveredOn, today)}` : 'Delivered'}</h2>
				<p>{client} has the final files.</p>
				<div class="acts">
					<a class="btn quiet" href="/projects/{id}/files#finals">Open the final files</a>
					{#if has('project.archive') && open}<button type="button" class="btn quiet" disabled={!ready} onclick={menu.archive}>Archive project</button>{/if}
				</div>
			</section>
		{/if}

		{#if before}
			<BeforeSent
				{client}
				items={missing}
				everSent={plan.ever_sent}
				{maySend}
				canSend={milestones.length > 0}
				{told}
				message={planMessage}
				{ready}
				busy={mutator.busy}
				onact={act}
				onsend={send}
			/>
		{/if}

		{#if now.rows.length > 0 || mine || checks.length > 0}
			<section class="now" data-testid="now">
				<List label="Now" count={now.rows.length + (mine ? 1 : 0) + checks.length}>
					{#each checks as c (c.request_id)}
						<ListRow
							testid="now-check"
							name="Check {c.milestone_name}, Draft {c.draft}"
							href={c.link}
							detail="Asked by {c.asked_by}.{c.look_at ? ` Look at: ${c.look_at}` : ''}"
							action={{ label: 'Check', name: `Check ${c.milestone_name}, Draft ${c.draft}`, href: c.link, testid: 'now-check-open' }}
						/>
					{/each}
					{#if mine}
						<ListRow
							testid="next-work"
							name="Your next work: {mine.task ?? mine.milestone}"
							onopen={() => panel.open(mine.milestoneId)}
							detail={`${rangeText(mine.start, mine.end, today)}${mine.task ? `, in ${mine.milestone}` : ''}`}
							action={{ label: mine.task ? 'Open the task' : 'Open it', onclick: () => panel.open(mine.milestoneId) }}
						/>
					{/if}
					<Things
						label="Now"
						rows={now.rows}
						{today}
						inList
						showProject={false}
						limit={3}
						waiting={overview.waiting}
						readOnly={data.previewing}
						lead={now.toDo > 0 && !sendHere && !movesDates}
						onassign={(t) => void planPart?.assign(t.milestone_id!)}
						ondates={(t) => void planPart?.setDates(t.milestone_id!)}
					/>
				</List>
			</section>
		{:else if !project.archived && !before && !delivered}
			<EmptyState testid="now" line={`Nothing for you.${nextDate ? ` Next: ${nextDate.name}, ${rowDay(nextDate.agreed_date ?? nextDate.planned_end, today)}` : ''}`} />
		{/if}

		{#if nobodyAnswers}
			<p class="dim" data-testid="record-nudge">
				Nobody at {client} can sign in to confirm. Use "Record the client's answer" when they agree{#if canInvite}, or <button type="button" class="link" disabled={!ready} onclick={addPerson}>add a person</button>{/if}.
			</p>
		{/if}
	</div>

	<PlanPart bind:this={planPart} {data} {actions} {ready} openId={opened?.id ?? null} bind:dirty={newDirty} bind:typed={nameTyped} onopen={(mid) => panel.open(mid)} onnote={() => (note = { id, name: project.name })} />

	{#if freelancer}
		{#if overview.lead && overview.lead.user_id !== myId}
			<section class="lead" aria-labelledby="lead-h">
				<h2 id="lead-h">Your lead</h2>
				<p data-testid="your-lead"><strong>{overview.lead.name}</strong> plans this project and deals with {client}. Ask them about the plan and what to work on.</p>
			</section>
		{/if}
	{:else if data.projectPeople || data.contact}
		<div class="part" data-testid="part-people">
			<ClientPeoplePart
				bind:this={peoplePart}
				projectId={id}
				{client}
				people={data.projectPeople}
				contact={data.contact}
				decisionWaits={head.decisionWaits}
				{canRecord}
				ready={ready && open}
				bind:dirty={peopleDirty}
			/>
		</div>
	{/if}
	{#if settings}
		<div class="part" data-testid="part-settings">
			<SettingsPart
				bind:this={settingsPart}
				{project}
				can={data.can}
				previewing={data.previewing}
				offerCompany={!plan.ever_sent}
				watermark={data.watermark}
				onsaved={() => void invalidateAll()}
				onrounds={() => panel.open('rounds')}
				delays={has('delay_flag.view') ? data.flags.length : null}
				ondelays={() => panel.open('delays')}
				bind:dirty={settingsDirty}
			/>
		</div>
	{/if}
	<div class="part" data-testid="part-brief">
		<BriefPart projectId={id} files={data.brief} note={freelancer ? null : project.brief_note} bind:sending bind:dirty={briefDirty} canEdit={has('project.edit') && !data.previewing} archived={project.archived} previewing={data.previewing} />
	</div>
</div>

<SidePanel {key} title={opened ? opened.name : key ? titles[key] : ''} onclose={panel.close} footer={foot} overlay>
	{#if opened}
		{#key opened.id}
			<MilestonePanel
				milestone={opened}
				row={rowOf(opened)}
				projectId={id}
				people={data.people}
				can={project.archived ? [] : data.can}
				{ready}
				planStatus={plan.plan_status}
				{today}
				changes={data.dateChanges.filter((c) => c.milestone_id === opened.id)}
				held={!!project.on_hold}
				bind:dirty={panelDirty}
				formId={FORM}
				onrequest={(kind, to) => actions.request(opened, kind, to)}
				onwithdraw={actions.withdraw}
				onsaid={canRecord ? (c) => clientSaid({ kind: 'date', id: c.id }) : undefined}
				onreopen={actions.canReopen(opened) ? () => (actions.reopening = opened) : undefined}
				onremove={() => void actions.remove(opened)}
			/>
		{/key}
		<FormMessage message={actions.message} />
	{:else if key === 'delays'}
		<DelaysPanel projectId={id} flags={data.flags} {milestones} canAdd={canRequest && open} formId={FORM} bind:dirty={panelDirty} />
	{:else if key === 'rounds'}
		<RoundsPanel projectId={id} canMarkNotCounted={has('round.mark_not_counted')} onchanged={() => {}} />
	{/if}
</SidePanel>

{#snippet saveButton(label: string)}
	<button class="btn" type="submit" form={FORM} aria-disabled={mutator.busy ? 'true' : undefined}>{mutator.busy ? 'Saving' : label}</button>
{/snippet}
{#snippet footMilestone()}{@render saveButton('Save milestone')}{/snippet}
{#snippet footDelay()}{@render saveButton('Record delay')}{/snippet}

<ClientSaid bind:open={said} projectId={id} subject={saidAbout} />
<NewDateDialog request={actions.newDate} onclose={() => (actions.newDate = null)} />
<NoteDialog project={note} onclose={() => (note = null)} />
<NoteDialog project={whyLate} late onclose={() => (whyLate = null)} />
<ReopenDialog projectId={id} milestone={actions.reopening} onclose={() => (actions.reopening = null)} />

<style>
	/* The same parts in the same rhythm as on Create. */
	.parts {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-7);
	}
	.top {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-4);
	}
	/* The grid owns the space around and between the parts. */
	.now > :global(*) {
		margin: 0;
	}
	.part {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-5);
	}
	.part > :global(section) {
		margin: 0;
	}
	p {
		margin: 0;
	}
	h2 {
		margin: 0;
		font: var(--t-head);
		color: var(--text-strong);
	}
	.delivered {
		display: grid;
		gap: var(--space-1);
		padding: var(--space-4) var(--space-5);
		background: var(--surface-1);
		border: 1px solid var(--border);
		border-left: 4px solid var(--success);
		border-radius: var(--radius-card);
	}
	.acts {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin-top: var(--space-2);
	}
	.lead {
		display: grid;
		gap: var(--space-3);
	}
	.lead strong {
		color: var(--text-strong);
	}
	.dim {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.link {
		padding: 0;
		border: 0;
		background: none;
		color: var(--text-strong);
		font: inherit;
		font-weight: 600;
		text-decoration: underline;
		text-underline-offset: 4px;
		cursor: pointer;
	}
	@media (max-width: 767px) {
		.parts {
			gap: var(--space-6);
			/* The page's small buttons are what is pressed here: full touch size. */
			--hit-s: var(--hit);
		}
		.acts > .btn {
			flex: 1 1 100%;
		}
	}
</style>
