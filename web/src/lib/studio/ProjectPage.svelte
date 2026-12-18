<!--
	One project, for the studio: what needs doing now, then the milestones as the spine. A row's dates,
	people and status change in place; its name opens the one side panel. Rare things are in "...".
-->
<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { afterNavigate, goto, invalidate, invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import { sendJson } from '$lib/api/client';
	import { addYears, formatInstant, rowDay } from '$lib/format';
	import ProjectMedia from '$lib/admin/ProjectMedia.svelte';
	import { loadReach, loadSending, planTold } from '$lib/notify/sending';
	import { withConsent, askAccessEnds } from '$lib/project/access-ends';
	import { viaPhrase } from '$lib/project/history';
	import { studioHead } from '$lib/project/head';
	import type { ChangeKind, DateChange, MilestoneKind, StudioMilestone } from '$lib/project/types';
	import ClientSaid from '$lib/said/ClientSaid.svelte';
	import type { Subject } from '$lib/said/said';
	import type { StudioProjectData } from '$lib/server/studio-project';
	import AddFiles from '$lib/upload/AddFiles.svelte';
	import { moveEntries } from '$lib/ui/menu-order';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import Select from '$lib/ui/Select.svelte';
	import SidePanel from '$lib/ui/SidePanel.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { PLUS } from '$lib/ui/icons';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { usePanel } from '$lib/ui/panel.svelte';
	import type { MenuEntry, Option } from '$lib/ui/types';
	import BriefUpload from './BriefUpload.svelte';
	import DatesCell from './DatesCell.svelte';
	import DelaysBanner from './DelaysBanner.svelte';
	import DelaysPanel from './DelaysPanel.svelte';
	import DetailsPanel from './DetailsPanel.svelte';
	import MediaPanel from './MediaPanel.svelte';
	import SharingSettings from './SharingSettings.svelte';
	import MilestonePanel from './MilestonePanel.svelte';
	import NewDateDialog, { type NewDate } from './NewDateDialog.svelte';
	import NoteDialog from './NoteDialog.svelte';
	import PeopleCell from './PeopleCell.svelte';
	import PlanTable from './PlanTable.svelte';
	import ProjectHead from './ProjectHead.svelte';
	import RoundsPanel from './RoundsPanel.svelte';
	import StatusCell from './StatusCell.svelte';
	import Things from './Things.svelte';
	import { KIND_HINT, showsWork, reviewFacts, versionTitle, type Row } from './milestones';
	import { goingText, stillGoing, UNDO_MESSAGES } from '$lib/review/share-rules';
	import { shareClock } from '$lib/review/share-clock.svelte';
	import { leftToDoLine } from './left-to-do';
	import { askPlanChange } from './plan-change';
	import { sendPlan } from './send-plan';
	import type { Thing } from './things';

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
	const base = $derived(`/api/projects/${id}`);
	const rowOf = (m: StudioMilestone): Row => overview.milestones.find((r) => r.id === m.id) ?? ({ ...m } as unknown as Row);

	let ready = $state(false);
	const canRecord = $derived(has('client_decision.record') && !project.archived);
	const canEdit = $derived(has('milestone.edit'));
	const canRequest = $derived(has('date_change.request'));
	const recordMin = $derived(project.created_on ? addYears(project.created_on, -1) : undefined);
	const noConfirmer = $derived(!!data.projectPeople && !data.projectPeople.has_confirmer);
	/** UX 10.9 / 12.1: a freelancer (the only studio person with an end date) works on her own jobs only. */
	const myId = $derived<string>(page.data.me?.user_id ?? '');
	const freelancer = $derived(!!page.data.me?.access_ends_on);
	/** May add a version to this milestone: a freelancer only to a job that is hers (the server's rule). */
	const mayAddTo = (r: Row) => has('version.upload') && !project.archived && !data.previewing && (!freelancer || (r.people ?? []).some((x) => x.user_id === myId));

	// ---- the one side panel
	let panelDirty = $state(false);
	const panel = usePanel({ dirty: () => panelDirty, refresh: true });
	const FORM = 'panel-form';
	const open = $derived(milestones.find((m) => m.id === panel.id) ?? null);
	const titles: Record<string, string> = {
		details: 'Project details',
		media: 'Watermark',
		sharing: 'Sharing and QC',
		delays: 'Client delays',
		rounds: 'Review rounds',
		new: 'New milestone'
	};
	const allowed = $derived<Record<string, boolean>>({
		details: has('project.edit'),
		media: has('watermark.manage'),
		sharing: has('version.share'),
		delays: has('delay_flag.view'),
		rounds: true,
		new: canEdit
	});
	const key = $derived(panel.id && (open || allowed[panel.id]) ? panel.id : null);
	const panelTitle = $derived(open ? open.name : key ? titles[key] : '');
	$effect(() => {
		// Nothing typed survives a closed panel.
		if (!key) panelDirty = false;
	});
	// People is a page now: an old address (`?open=people`) goes to it.
	$effect(() => {
		if (panel.id === 'people') void goto(`/projects/${encodeURIComponent(id)}/people`, { replaceState: true });
	});

	// ---- "Now"
	// What puts the delivery at risk (an unanswered date move) comes first and carries the one main button.
	// UX 10.9: what waits on the client is shown to whoever can do something about it (record the
	// answer, or invite the client's people), not to a freelancer who can do neither.
	const seesClientChase = $derived(canRecord || has('client.invite'));
	const waitingRows = $derived<Thing[]>(
		seesClientChase ? overview.waiting.map((t) => ({ ...t, actions: canRecord ? t.actions : t.actions.filter((a) => a !== 'record_answer') })) : []
	);
	const risky = $derived(project.health !== 'on_track' && project.health_reason?.code === 'date_change_waiting' ? waitingRows.find((t) => t.kind === 'decide_date_change') : undefined);
	/** A late answer the delay banner already asks about (0127): not said twice on one page. */
	const inBanner = (t: Thing) => t.kind === 'client_late' && !!data.delays?.suggestions.some((s) => s.cause === 'client_late' && s.subject === t.version_id);
	const now = $derived<Thing[]>([
		...(risky ? [risky] : []),
		// Sending the plan is the button under the plan itself.
		...overview.needs_you.filter((t) => t.kind !== 'plan_not_sent' && !inBanner(t)),
		...waitingRows.filter((t) => t !== risky)
	]);
	const toDo = $derived(overview.needs_you.filter((t) => t.kind !== 'plan_not_sent' && !inBanner(t)).length + (risky ? 1 : 0));
	const nextDate = $derived(milestones.find((m) => m.status !== 'done'));

	let said = $state(false);
	let saidAbout = $state<Subject | null>(null);
	function clientSaid(about: Subject | null = null) {
		saidAbout = about;
		said = true;
	}
	let note = $state<{ id: string; name: string } | null>(null);

	// ---- the plan
	let planMessage = $state('');
	let told = $state('');
	let editing = $state(false);
	let editButton = $state<HTMLButtonElement>();
	/** UX 13.2: back from the editor, the keyboard is on "Edit the plan" again. */
	async function closeEditor() {
		editing = false;
		await tick();
		editButton?.focus();
	}
	const unsent = $derived(plan.plan_status === 'draft' && milestones.length > 0);
	const maySend = $derived(has('plan.send') && !project.archived);
	const canRecordPlan = $derived(canRecord && (plan.plan_status === 'sent' || has('plan.send')));
	/** What a new project still lacks, for whoever plans it (AI helper plan, Phase 2). */
	const leftLine = $derived(
		!project.archived && !data.previewing && (canEdit || maySend)
			? leftToDoLine({ milestones, clientPeople: data.projectPeople ? data.projectPeople.people.filter((x) => x.status !== 'withdrawn').length : null, planEverSent: plan.ever_sent })
			: ''
	);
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
	// A refusal to send is about the plan as it was: any change to it clears the sentence. A live
	// reload that brings the same plan again is no change.
	const planAsItIs = $derived(JSON.stringify(data.milestones));
	$effect(() => {
		void planAsItIs;
		planMessage = '';
	});
	async function send() {
		planMessage = '';
		const out = await sendPlan({
			projectId: id,
			mutator,
			milestones,
			canInvite: has('client.invite'),
			canRecord: canRecordPlan,
			again: plan.plan_status === 'sent'
		});
		await tick();
		planMessage = out.message;
	}
	const planLine = $derived.by(() => {
		const s = plan.snapshot;
		if (plan.plan_status === 'draft') {
			if (!plan.ever_sent) return 'Not sent to the client yet';
			return project.plan_update === 'not_sent'
				? 'Changed and not sent. The client still sees the plan they confirmed'
				: 'Changed after it was sent. Send it again so the client can confirm it';
		}
		if (plan.plan_status === 'sent') return `Sent${s ? ` ${formatInstant(s.sent_at)}` : ''}, waiting for ${client} to confirm`;
		if (s?.on_behalf) return `Confirmed ${viaPhrase(s.on_behalf.via)}, ${rowDay(s.on_behalf.agreed_on, today)}. Recorded by ${s.on_behalf.recorded_by.name}`;
		return `Confirmed${s?.confirmed_by ? ` by ${s.confirmed_by.name}` : ''}${s?.confirmed_at ? `, ${formatInstant(s.confirmed_at)}` : ''}`;
	});

	// ---- milestones
	const live = $derived(milestones.filter((m) => m.status !== 'done'));
	const finished = $derived(milestones.filter((m) => m.status === 'done'));
	let showFinished = $state(false);
	let rowMessage = $state('');

	async function move(m: StudioMilestone, by: -1 | 1) {
		if (mutator.busy) return;
		const ids = milestones.map((x) => x.id);
		const from = ids.indexOf(m.id);
		const to = from + by;
		if (to < 0 || to >= ids.length) return;
		const before = [...ids];
		// Moving a client milestone changes what a sent plan shows (the API withdraws it).
		const asks = { what: 'move' as const, shown: [m, milestones[to]].some((x) => x.kind !== 'internal') };
		const withdraws = plan.plan_status === 'sent' && asks.shown;
		if (!(await askPlanChange(plan.plan_status, asks))) return;
		[ids[from], ids[to]] = [ids[to], ids[from]];
		const reorder = (list: string[]) => sendJson(fetch, 'POST', `${base}/milestones/reorder`, { ids: list });
		rowMessage = '';
		const result = await mutator.run(() => reorder(ids), { done: 'Order saved.', undo: withdraws ? undefined : () => reorder(before) });
		rowMessage = messageOf(result, { confirmed: withdraws });
	}

	async function remove(m: StudioMilestone) {
		if (mutator.busy) return;
		const facing = m.kind !== 'internal';
		const tasks = (m.tasks ?? []).length;
		const ok = await confirmAction({
			title: `Remove “${m.name}”?`,
			body:
				facing && plan.plan_status === 'confirmed'
					? 'The client agreed this plan. Removing a client milestone reopens it: you then send the plan to them again to confirm.'
					: facing && plan.plan_status === 'sent'
						? 'The plan sent to the client changes, so it goes back to Draft and needs sending again.'
						: tasks > 0
							? `Its ${tasks} ${tasks === 1 ? 'task is' : 'tasks are'} removed too. This can't be undone.`
							: "This can't be undone.",
			confirmLabel: 'Remove milestone',
			danger: true
		});
		if (!ok) return;
		const call = (accept: boolean) =>
			mutator.run(() => sendJson(fetch, 'DELETE', withConsent(`${base}/milestones/${m.id}`, accept)), {
				done: 'Milestone removed.',
				onOk: () => {
					panelDirty = false;
					if (panel.id === m.id) panel.close();
				}
			});
		rowMessage = '';
		let result = await call(false);
		const agreed = await askAccessEnds(result);
		if (agreed === false) return;
		if (agreed) result = await call(true);
		rowMessage = messageOf(result, { confirmed: true });
	}

	// ---- an agreed date or milestone: one question to the client
	let newDate = $state<NewDate | null>(null);
	function request(m: StudioMilestone, kind: ChangeKind = 'move', to?: string) {
		if (!m.agreed_date) return;
		if (data.dateChanges.some((c) => c.status === 'pending' && c.milestone_id === m.id)) {
			rowMessage = `${m.name}: a change waits for the client already. Record their answer or withdraw it first.`;
			return;
		}
		if (plan.plan_status === 'sent') {
			rowMessage = `${m.name}: the plan is with the client. You can ask for a change once they confirm it.`;
			return;
		}
		if (!canRequest) {
			rowMessage = `${m.name}: ${rowDay(m.agreed_date, today)} is agreed with the client. Someone who may ask them has to move it.`;
			return;
		}
		newDate = { projectId: id, milestoneId: m.id, name: m.name, agreed: m.agreed_date, kind, to, min: recordMin, nobodyCanAnswer: noConfirmer };
	}
	async function withdraw(c: DateChange) {
		if (mutator.busy) return;
		const ok = await confirmAction({
			title: 'Withdraw this request?',
			body:
				c.kind === 'move'
					? `${c.milestone_name}: the request to move ${rowDay(c.from_date, today)} to ${rowDay(c.to_date, today)} is cancelled and the agreed date stays.`
					: `${c.milestone_name}: the request to ${c.kind === 'remove' ? 'remove it' : 'make it internal'} is cancelled and it stays as agreed.`,
			confirmLabel: 'Withdraw request',
			danger: true
		});
		if (!ok) return;
		rowMessage = messageOf(await mutator.run(() => sendJson(fetch, 'POST', `/api/date-changes/${c.id}/withdraw`), { done: 'Request withdrawn.' }), { confirmed: true });
	}

	// ---- UX 6.1: a share in its hold, with its Undo, also here (not only in the review room)
	const clock = shareClock();
	// A hold that has run out: read the page again until the share has gone (the runner's turn).
	$effect(() => {
		const due = overview.milestones.some((r) => r.latest_version?.share_due_at && !stillGoing(r.latest_version.share_due_at, clock.now));
		if (!due) return;
		const t = setInterval(() => void invalidate('app:versions').catch(() => {}), 4000);
		return () => clearInterval(t);
	});
	async function undoShare(vid: string) {
		if (mutator.busy) return;
		rowMessage = '';
		const result = await mutator.run(() => sendJson(fetch, 'DELETE', `${base}/versions/${encodeURIComponent(vid)}/share`), {
			messages: UNDO_MESSAGES,
			done: 'Not shared. The client saw nothing.'
		});
		rowMessage = messageOf(result, { confirmed: true });
	}

	// ---- reopening a finished review
	let reopening = $state<StudioMilestone | null>(null);
	let reason = $state('');
	let reopenMessage = $state('');
	const canReopen = (m: StudioMilestone) => has('version.share') && !project.archived && m.kind === 'review' && m.status === 'done';
	function reopen(m: StudioMilestone) {
		reason = '';
		reopenMessage = '';
		reopening = m;
	}
	async function reopenNow() {
		if (!reopening || mutator.busy) return;
		if (!reason.trim()) {
			reopenMessage = 'Write the reason the client reads.';
			return;
		}
		const m = reopening;
		const result = await mutator.run(() => sendJson(fetch, 'POST', `${base}/milestones/${m.id}/review/reopen`, { reason: reason.trim() }), {
			done: 'Review reopened. Share the next version when it is ready.'
		});
		if (result.status === 'ok') reopening = null;
		else reopenMessage = messageOf(result);
	}

	// ---- UX D4: milestones follow their start dates (Final delivery last) unless ordered by hand
	const byDate = $derived(project.milestone_order === 'date');
	async function setOrder(order: 'date' | 'manual') {
		if (mutator.busy) return;
		const asks = { what: 'move' as const, shown: true };
		if (order === 'date' && !(await askPlanChange(plan.plan_status, asks))) return;
		rowMessage = '';
		const result = await mutator.run(() => sendJson(fetch, 'PUT', `${base}/milestones/order`, { order }), {
			done: order === 'date' ? 'Milestones now follow their start dates.' : 'You can now move milestones by hand.'
		});
		rowMessage = messageOf(result, { confirmed: order === 'date' });
	}

	const menuOf = (m: StudioMilestone): MenuEntry[] => {
		const i = milestones.indexOf(m);
		const pending = data.dateChanges.find((c) => c.status === 'pending' && c.milestone_id === m.id);
		return [
			...(canEdit && !byDate
				? [
						...moveEntries(i, milestones.length, (by) => void move(m, by))
					]
				: []),
			...(m.agreed_date && canRequest && !pending && plan.plan_status !== 'sent' ? [{ label: 'Ask for a new date', onselect: () => request(m) }] : []),
			...(pending && canRecord ? [{ label: "Record the client's answer", onselect: () => clientSaid({ kind: 'date', id: pending.id }) }] : []),
			...(pending && canRequest ? [{ label: 'Withdraw request', onselect: () => void withdraw(pending) }] : []),
			...(canReopen(m) ? [{ label: 'Reopen review', onselect: () => reopen(m) }] : []),
			...(canEdit && m.kind !== 'delivery' && !m.agreed_date ? [{ label: 'Remove', danger: true, onselect: () => void remove(m) }] : [])
		];
	};

	// ---- a new milestone
	const hasDelivery = $derived(milestones.some((m) => m.kind === 'delivery'));
	const fresh = () => ({ name: '', kind: (hasDelivery || milestones.length === 0 ? 'review' : 'delivery') as MilestoneKind, start: '', end: '' });
	const kindOptions = $derived<Option[]>([
		{ value: 'review', label: 'Review' },
		{ value: 'internal', label: 'Internal' },
		...(hasDelivery ? [] : [{ value: 'delivery', label: 'Final delivery' }])
	]);
	let add = $state({ name: '', kind: 'review' as MilestoneKind, start: '', end: '' });
	let addTried = $state(false);
	let addMessage = $state('');
	let lastKey: string | null = null;
	$effect(() => {
		if (key === 'new' && lastKey !== 'new') {
			add = fresh();
			addTried = false;
			addMessage = '';
		}
		lastKey = key;
		if (key === 'new') panelDirty = add.name.trim() !== '' || add.start !== '' || add.end !== '';
	});
	async function addMilestone(event: SubmitEvent) {
		event.preventDefault();
		if (mutator.busy) return;
		addTried = true;
		addMessage = '';
		if (!add.name.trim() || !add.start || !add.end) return;
		const asks = { what: 'add' as const, shown: add.kind !== 'internal', joins: add.kind !== 'internal' };
		if (!(await askPlanChange(plan.plan_status, asks))) return;
		const result = await mutator.run(
			() => sendJson(fetch, 'POST', `${base}/milestones`, { name: add.name.trim(), kind: add.kind, planned_start: add.start, planned_end: add.end }),
			{
				done: 'Milestone added.',
				onOk: () => {
					add = { ...fresh(), kind: 'review' };
					addTried = false;
				}
			}
		);
		addMessage = messageOf(result, { confirmed: plan.plan_status !== 'draft' && asks.shown });
	}

	// ---- the project itself
	async function archive() {
		if (mutator.busy) return;
		const put = (on: boolean) => sendJson(fetch, 'POST', `${base}/${on ? 'archive' : 'unarchive'}`);
		if (project.archived) {
			rowMessage = messageOf(await mutator.run(() => put(false), { done: 'Project restored to the list.' }));
			return;
		}
		const ok = await confirmAction({
			title: `Archive ${project.name}?`,
			body: 'It leaves the projects list (you can still open it and bring it back later). Nothing is deleted.',
			confirmLabel: 'Archive project'
		});
		if (!ok) return;
		const result = await mutator.run(() => put(true), {
			done: 'Project archived.',
			undo: () => put(false),
			invalidate: false,
			onOk: () => goto('/')
		});
		rowMessage = messageOf(result, { confirmed: true });
	}
	/** The Pause dialog (0126). */
	let pausing = $state(false);
	const mayPause = $derived(!!data.delays?.can_pause && !data.delays?.paused && !project.archived && project.stage !== 'delivered');
	const menu = $derived<MenuEntry[]>([
		...(allowed.details ? [{ label: 'Project details', onselect: () => panel.open('details') }] : []),
		...(mayPause ? [{ label: 'Put the project on hold', onselect: () => (pausing = true) }] : []),
		...(allowed.sharing ? [{ label: 'Sharing and QC', onselect: () => panel.open('sharing') }] : []),
		...(allowed.media ? [{ label: 'Watermark', onselect: () => panel.open('media') }] : []),
		...(allowed.delays ? [{ label: 'Client delays', onselect: () => panel.open('delays') }] : []),
		{ label: 'Review rounds', onselect: () => panel.open('rounds') },
		...(canEdit && !project.archived && milestones.length > 1
			? [{ label: byDate ? 'Order milestones by hand' : 'Order milestones by start date', onselect: () => void setOrder(byDate ? 'manual' : 'date') }]
			: []),
		...(plan.plan_status === 'sent' && maySend ? [{ label: 'Send the plan again', onselect: () => void send() }] : []),
		...(has('project.archive') ? [{ label: project.archived ? 'Bring back from the archive' : 'Archive project', onselect: () => void archive() }] : [])
	]);

	// ---- the head, the same on every tab of the project
	const head = $derived(
		studioHead({ overview, plan, dateChanges: data.dateChanges, projectPeople: data.projectPeople, studioPeople: data.studioPeople, contact: data.contact })
	);

	/** Links of messages, the schedule and old pages: `#plan`, `#milestone-…`, `#change-…`. */
	async function followHash() {
		const hash = location.hash.slice(1);
		const m = /^milestone-(.+)$/.exec(hash)?.[1];
		const change = /^change-(.+)$/.exec(hash)?.[1];
		const target = m ?? data.dateChanges.find((c) => c.id === change)?.milestone_id ?? null;
		if (target && milestones.some((x) => x.id === target)) {
			if (finished.some((x) => x.id === target)) showFinished = true;
			await tick();
			document.getElementById(`milestone-${target}`)?.scrollIntoView({ block: 'center' });
			if (m && panel.id !== m) panel.open(m);
		} else if (hash === 'studio-note-editor') note = { id, name: project.name };
		// UX 10.3: "No" to the plan, recorded from anywhere, lands here with the plan open for changes.
		else if (hash === 'edit-plan' && canEdit && !project.archived && !data.previewing) {
			editing = true;
			panel.close();
			await tick();
			document.getElementById('plan')?.scrollIntoView({ block: 'start' });
		}
		else if (hash === 'client-said' && canRecord && !data.previewing) clientSaid();
	}
	/** The panel's one Save, only when there is something to save (a new thing always has it). */
	const foot = $derived(
		open && panelDirty && canEdit ? footMilestone : key === 'details' ? footDetails : key === 'new' ? footNew : key === 'delays' && canRequest && !project.archived ? footDelay : undefined
	);
	const asked = (m: StudioMilestone) => data.dateChanges.find((c) => c.status === 'pending' && c.milestone_id === m.id);
</script>

<ProjectHead
	{id}
	{head}
	menu={data.previewing ? [] : menu}
	onsaid={canRecord && !data.previewing ? () => clientSaid() : undefined}
/>

{#if project.archived}
	<div class="archived">
		<p>This project is archived: it is not in the list and takes no new work.</p>
		<ProjectMedia {project} />
	</div>
{/if}

<BriefUpload projectId={id} />

<DelaysBanner {id} {client} delays={data.delays} {today} readOnly={data.previewing || project.archived} bind:pausing />

{#if freelancer && overview.lead && overview.lead.user_id !== myId}
	<p class="your-lead" data-testid="your-lead">Your lead: <strong>{overview.lead.name}</strong>. They plan this project and deal with {client}.</p>
{/if}

{#if now.length > 0}
	<section class="now" data-testid="now">
		<List label="Now" count={now.length}>
			<Things label="Now" rows={now} {today} inList showProject={false} limit={3} waiting={overview.waiting} waitingButton="record" readOnly={data.previewing} lead={toDo > 0 && !(unsent && maySend)} />
		</List>
	</section>
{:else if !project.archived && !unsent}
	<div class="nothing">
		<EmptyState testid="now" line={`Nothing for you.${nextDate ? ` Next: ${nextDate.name}, ${rowDay(nextDate.agreed_date ?? nextDate.planned_end, today)}` : ''}`} />
	</div>
{/if}

<section id="plan" aria-label="Plan">
	<div class="plan-head">
		<h2 tabindex="-1">Milestones</h2>
		<span class="gap"></span>
		{#if canEdit && !project.archived && !editing && milestones.length > 0}
			<button type="button" class="btn quiet small" bind:this={editButton} disabled={!ready} onclick={() => ((editing = true), panel.close())}>Edit the plan</button>
		{/if}
	</div>
	<div class="plan-notes">
		{#if leftLine}<p class="left" data-testid="left-to-do">{leftLine}</p>{/if}
		<p data-testid="plan-status">{planLine}{#if milestones.length > 1}<span class="order" data-testid="plan-order">{byDate ? ' · By start date, Final delivery last' : ' · In your own order'}</span>{/if}</p>
		<p class="client-note" data-testid="client-note">
			{#if project.studio_note}Note to the client: “{project.studio_note.body}”{:else}No note to the client.{/if}
			{#if has('studio_note.post') && !data.previewing}
				<button type="button" class="btn text small" aria-label={project.studio_note ? 'Change the note to the client' : 'Write a note to the client'} onclick={() => (note = { id, name: project.name })}>{project.studio_note ? 'Change the note' : 'Write a note to the client'}</button>
			{/if}
		</p>
	</div>
	{#if plan.plan_status === 'confirmed' && plan.snapshot?.on_behalf}
		<p class="note-line" data-testid="plan-record-note">Note for the record: “{plan.snapshot.on_behalf.note}”</p>
	{/if}
	<FormMessage message={rowMessage} />
	{#if editing}
		<PlanTable projectId={id} {milestones} people={data.people} canAssign={has('task.assign')} planStatus={plan.plan_status} {byDate}
			onclose={() => void closeEditor()}
			onlater={(mid, to) => {
				const m = milestones.find((x) => x.id === mid);
				if (m) request(m, 'move', to);
			}}
		/>
	{:else}
		{#snippet rows(list: StudioMilestone[])}
			{#each list as m (m.id)}
				{@const r = rowOf(m)}
				{@const pending = asked(m)}
				<ListRow
					id="milestone-{m.id}"
					testid="milestone"
					name={m.name}
					onopen={() => panel.open(m.id)}
					selected={panel.id === m.id}
					menu={menuOf(m)}
				>
					{#snippet detail()}
						<PeopleCell milestone={m} projectId={id} people={data.people} canAssign={has('task.assign') && !project.archived && !data.previewing} />
					{/snippet}
					{#snippet date()}
						<DatesCell milestone={m} projectId={id} planStatus={plan.plan_status} canEdit={canEdit && !project.archived && !data.previewing} onlater={(to) => request(m, 'move', to)} />
						{#if m.dates_placeholder}<span class="warn">Template dates</span>{/if}
						<!-- The same day as the end beside it is not written out twice. -->
						{#if m.agreed_date}<span class="agreed">Agreed with the client <span class:sr-only={m.agreed_date === m.planned_end}>{rowDay(m.agreed_date, today)}</span></span>{/if}
						{#if pending}<span class="asked" id="change-{pending.id}">{pending.kind === 'move' ? `Move to ${rowDay(pending.to_date, today)}: waiting for the client` : pending.kind === 'remove' ? 'Take it off: waiting for the client' : 'Make it internal: waiting for the client'}</span>{/if}
					{/snippet}
					{#snippet status()}<StatusCell milestone={m} row={r} projectId={id} canEdit={has('task.edit') && !project.archived && !data.previewing} />{/snippet}
				</ListRow>
				{#if showsWork(r, m.kind, mayAddTo(r)) && (has('version.view_internal') || has('version.view_shared'))}
					<li class="more" data-testid="milestone-work" aria-label="Work on {m.name}">
						<div>
							{#if r.latest_version}
								<strong>{versionTitle(r, today)}</strong>
								{#if r.latest_version.share_due_at && stillGoing(r.latest_version.share_due_at, clock.now)}
									<span data-testid="share-hold">{goingText(r.latest_version.share_due_at, clock.now, client, false)}</span>
									{#if r.latest_version.share_undo && !data.previewing}<button type="button" class="btn text small" data-testid="undo-share" onclick={() => void undoShare(r.latest_version!.id)}>Undo<span class="sr-only"> sharing {m.name}</span></button>{/if}
								{:else if reviewFacts(r, today).length > 0}<span>{reviewFacts(r, today).join(', ')}</span>{/if}
							{:else}<span>No files yet</span>{/if}
						</div>
						<div class="links">
							{#if m.kind === 'delivery'}
								<a href="/projects/{id}/files#finals">Final files</a>
							{:else}
								{#if r.latest_version}<a class="btn quiet small" href="/projects/{id}/versions/{r.latest_version.id}" aria-label="Open {m.name}">{(r.comments?.open ?? 0) > 0 ? 'Open the comments' : 'Open'}</a>{/if}
								{#if mayAddTo(r)}<span class="add-link"><AddFiles project={id} milestoneId={m.id} milestoneName={m.name} label="Add a version" small /></span>{/if}
							{/if}
						</div>
					</li>
				{/if}
			{/each}
		{/snippet}
		<List label="Milestones" hideLabel count={milestones.length}>
			{#snippet empty()}<EmptyState line="No milestones yet. The last one is the final delivery." />{/snippet}
			{#if finished.length > 0}
				<li class="fold">
					<button type="button" class="btn text small" aria-expanded={showFinished} onclick={() => (showFinished = !showFinished)}>
						{showFinished ? 'Hide' : 'Show'} {finished.length} finished
					</button>
				</li>
				{#if showFinished}{@render rows(finished)}{/if}
			{/if}
			{@render rows(live)}
		</List>
		{#if canEdit && !project.archived}
			<button type="button" class="btn quiet small add" disabled={!ready} onclick={() => panel.open('new')}><Icon path={PLUS} size={18} />Add milestone</button>
			{#if !hasDelivery}<p class="note-line">The plan needs its final delivery before it can be sent.</p>{/if}
		{/if}
	{/if}

	{#if !editing && plan.plan_status !== 'confirmed' && !project.archived && (maySend || canRecordPlan)}
		<div class="send">
			{#if unsent && maySend}
				<button type="button" class="btn" data-guide="send-plan" disabled={!ready} aria-disabled={mutator.busy ? 'true' : undefined} onclick={send}>
					{plan.ever_sent ? 'Send the new plan' : 'Send plan'}
				</button>
				<p>{told}</p>
			{/if}
			<FormMessage message={planMessage} />
			{#if noConfirmer && canRecordPlan && milestones.length > 0}
				<p class="note-line" data-testid="record-nudge">Nobody at {client} can sign in to confirm. Use "Record the client's answer" when they agree, or invite someone under Team.</p>
			{/if}
		</div>
	{/if}
</section>

<!-- Lane E hook-up (5.7): Sharing and QC opens over the page; the menu keeps its labels. -->
<SidePanel {key} title={panelTitle} onclose={panel.close} footer={foot} overlay={key === 'sharing'}>
	{#if open}
		{#key open.id}
			<MilestonePanel
				milestone={open}
				row={rowOf(open)}
				projectId={id}
				people={data.people}
				can={project.archived ? [] : data.can}
				{ready}
				planStatus={plan.plan_status}
				{today}
				changes={data.dateChanges.filter((c) => c.milestone_id === open.id)}
				bind:dirty={panelDirty}
				formId={FORM}
				onrequest={(kind, to) => request(open, kind, to)}
				onwithdraw={withdraw}
				onsaid={canRecord ? (c) => clientSaid({ kind: 'date', id: c.id }) : undefined}
				onreopen={canReopen(open) ? () => reopen(open) : undefined}
				onremove={() => void remove(open)}
			/>
		{/key}
		<FormMessage message={rowMessage} />
	{:else if key === 'details'}
		<DetailsPanel {project} formId={FORM} offerCompany={!plan.ever_sent} bind:dirty={panelDirty} onsaved={panel.close} />
	{:else if key === 'sharing'}
		<SharingSettings projectId={id} shareBy={project.share_by} qcRequired={project.qc_required} archived={project.archived} onsaved={() => void invalidateAll()} />
	{:else if key === 'media'}
		<MediaPanel projectId={id} can={data.can} />
	{:else if key === 'delays'}
		<DelaysPanel projectId={id} flags={data.flags} {milestones} canAdd={canRequest && !project.archived} formId={FORM} bind:dirty={panelDirty} />
	{:else if key === 'rounds'}
		<RoundsPanel projectId={id} canMarkNotCounted={has('round.mark_not_counted')} onchanged={() => {}} />
	{:else if key === 'new'}
		<form id={FORM} class="new ui-form" onsubmit={addMilestone} oninput={() => (addMessage = '')} onchange={() => (addMessage = '')} novalidate>
			<Field label="Name" width="full" error={addTried && !add.name.trim() ? 'Give it a name.' : ''}>
				{#snippet children(a)}<input class="input" type="text" maxlength="120" bind:value={add.name} {...a.input} />{/snippet}
			</Field>
			<Field label="Kind" width="full" hint={KIND_HINT[add.kind]}>
				{#snippet children(a)}
					<Select
						bind:value={add.kind}
						options={kindOptions}
						onValueChange={() => (addMessage = '')}
						{...a.kit}
					/>
				{/snippet}
			</Field>
			<Field label="Starts" width="date" error={addTried && !add.start ? 'Choose the first day.' : ''}>
				{#snippet children(a)}<DatePicker bind:value={add.start} label="Starts" {...a.kit} />{/snippet}
			</Field>
			<Field label="Ends" width="date" error={addTried && !add.end ? 'Choose the last day.' : ''}>
				{#snippet children(a)}<DatePicker bind:value={add.end} label="Ends" {...a.kit} />{/snippet}
			</Field>
			<FormMessage message={addMessage} />
		</form>
	{/if}
</SidePanel>

{#snippet saveButton(label: string)}
	<button class="btn" type="submit" form={FORM} aria-disabled={mutator.busy ? 'true' : undefined}>{mutator.busy ? 'Saving' : label}</button>
{/snippet}
{#snippet footMilestone()}{@render saveButton('Save milestone')}{/snippet}
{#snippet footDetails()}{@render saveButton('Save details')}{/snippet}
{#snippet footNew()}{@render saveButton('Add milestone')}{/snippet}
{#snippet footDelay()}{@render saveButton('Record delay')}{/snippet}

<ClientSaid bind:open={said} projectId={id} subject={saidAbout} />
<NewDateDialog request={newDate} onclose={() => (newDate = null)} />
<NoteDialog project={note} onclose={() => (note = null)} />

<Dialog
	open={reopening !== null}
	title="Reopen the review of {reopening?.name ?? ''}?"
	size="sm"
	dismissible={!mutator.busy && !reason.trim()}
	onOpenChange={(o) => {
		if (!o) reopening = null;
	}}
>
	<p>The milestone goes back to In progress and its approvals stay. Share the next version for the client to review it.</p>
	<Field label="Reason" hint="The client reads it in the project history" width="full">
		{#snippet children(a)}<textarea class="input" rows="3" maxlength="500" bind:value={reason} {...a.input}></textarea>{/snippet}
	</Field>
	<FormMessage message={reopenMessage} />
	<div class="ui-dialog__actions">
		<button type="button" class="btn quiet" onclick={() => (reopening = null)}>Cancel</button>
		<button type="button" class="btn" aria-disabled={mutator.busy ? 'true' : undefined} onclick={reopenNow}>Reopen review</button>
	</div>
</Dialog>

<style>
	.archived {
		margin: 0 0 var(--space-5);
	}
	.your-lead {
		margin: 0 0 var(--space-5);
		color: var(--text-2);
	}
	.your-lead strong {
		color: var(--text-strong);
	}
	.now {
		margin: 0 0 var(--space-6);
	}
	/* The same heading as "Now" above it (a List's): the plan is the page's main content, so it
	   never reads as a small grey caption under a card (review 3.8). */
	.plan-head h2 {
		margin: 0;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.nothing {
		margin: 0 0 var(--space-6);
	}
	.plan-head {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0 var(--space-4);
		min-height: var(--hit);
		border-bottom: 1px solid var(--border);
	}
	.plan-head .gap {
		flex: 1;
	}
	/* One quiet block under the heading: the plan's state, then the note to the client. */
	.plan-notes {
		padding: var(--space-2) 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.plan-notes p {
		margin: 0;
	}
	.plan-notes .left {
		color: var(--warning);
	}
	.plan-head h2:focus {
		outline: none;
	}
	#plan :global(.date > span) {
		display: block;
	}
	/* UX 3.3: read-only dates stand as tall as the date button, so the line under them never overlaps. */
	#plan :global(.date > .inline > span) {
		display: flex;
		align-items: center;
		min-height: var(--hit);
	}
	/* Close under the dates it belongs to. */
	#plan :global(.date > span.agreed) {
		margin-top: calc(-1 * var(--space-2));
	}
	.warn {
		color: var(--warning);
	}
	.asked {
		color: var(--client);
	}
	.more {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: 0 var(--space-4);
		padding: 0 var(--space-4) var(--space-2);
		border-bottom: 1px solid var(--border);
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	#plan :global(li.row:has(+ .more)) {
		border-bottom-color: transparent;
		padding-bottom: var(--space-1);
	}
	.more strong {
		margin-right: var(--space-2);
		font: var(--t-label);
		color: var(--text);
	}
	.links {
		display: flex;
		flex-wrap: wrap;
		align-items: start;
		gap: 0 var(--space-4);
	}
	/* The row's links and buttons keep their own sizes (compact 28, 36 on touch: review 4.1, 4.4). */
	.links a:not(.btn) {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit-s);
	}
	.fold {
		min-height: 0;
		padding: var(--space-1) var(--space-2);
		border-bottom: 1px solid var(--border);
	}
	.add {
		margin-top: var(--space-3);
	}
	.send {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
		margin-top: var(--space-5);
	}
	.send p {
		flex: 1 1 20rem;
		margin: 0;
	}
	/* A grey note under the plan. Not `.small`: that name is also the compact button's, and a page
	   style under it dimmed "Edit the plan" and "Add milestone" (UX review 4.1). */
	.note-line {
		margin: var(--space-2) 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	/* The client's note stands with the plan it is about: beside the plan's own line when there is
	   room, under it on a phone (the head wraps). */
	.plan-notes .client-note {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0 var(--space-3);
	}
	/* The upload card under "Add a version" takes the row's whole width, not the button's (3.7). */
	.add-link {
		display: contents;
	}
	.new {
		display: grid;
		gap: var(--space-4);
	}
	/* The container owns the gap. */
	form.new :global(.fld + .fld) {
		margin: 0;
	}
	/* Dates need more room than a plain list gives them. */
	@media (min-width: 768px) {
		#plan :global(li.row) {
			grid-template-columns: minmax(0, 1.3fr) minmax(0, 1fr) 13.5rem 9.5rem var(--hit);
		}
	}
	/* Beside an open panel on a small laptop: the people go under the name. */
	#plan {
		container: plan / inline-size;
	}
	@container plan (max-width: 820px) {
		@media (min-width: 768px) {
			#plan :global(li.row) {
				grid-template-columns: minmax(0, 1fr) 11rem 8.5rem var(--hit);
				gap: 0 var(--space-3);
			}
			#plan :global(li.row > .detail) {
				grid-area: 2 / 1;
			}
			#plan :global(li.row .name button) {
				display: inline-block;
				padding: 2px 0;
			}
			#plan :global(li.row.selected > .detail) {
				padding-left: var(--space-3);
			}
			#plan :global(li.row > :is(.date, .status, .menu)) {
				grid-row: 1 / 3;
			}
		}
	}
	/* Phone: in line with the row above it (the boxed list's rows are inset by --space-3). */
	@media (max-width: 767px) {
		.more {
			padding: 0 var(--space-3) var(--space-3);
		}
		/* A milestone is name and state, who and when, then its files: about a third less height. */
		#plan :global(li.row) {
			row-gap: 2px;
			padding-block: var(--space-2);
		}
		#plan :global(li.row .date) {
			display: flex;
			flex-wrap: wrap;
			gap: 0 var(--space-2);
		}
		#plan :global(li.row .date > span) {
			display: inline;
		}
	}
</style>
