<script lang="ts">
	import { onMount, tick, untrack } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import HealthBadge from '$lib/components/HealthBadge.svelte';
	import StageSteps from '$lib/components/StageSteps.svelte';
	import TurnBadge from '$lib/components/TurnBadge.svelte';
	import { addYears, formatDay, formatInstant } from '$lib/format';
	import { NOTICE_TEXT, NOTICE_TEXT_PLAIN, errorText } from '$lib/admin/errors';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { fieldCopy, messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { outcomeOf, recordDecision } from '$lib/ui/record.svelte';
	import History from './History.svelte';
	import { viaPhrase } from './history';
	import MilestoneCard from './MilestoneCard.svelte';
	import ProjectPeople from './ProjectPeople.svelte';
	import ProjectSettings from './ProjectSettings.svelte';
	import ReviewSummary from './ReviewSummary.svelte';
	import { roundsUsedLine } from '$lib/review/round-lines';
	import type {
		ChangeKind,
		DateChange,
		DelayFlag,
		HistoryEntryStudio,
		OnBehalfStudio,
		PeopleStudio,
		Person,
		SendResult,
		StudioMilestone,
		StudioPlan,
		StudioProject
	} from './types';

	let {
		id,
		project,
		milestones,
		plan,
		dateChanges,
		flags,
		people,
		projectPeople,
		history = [],
		can
	}: {
		id: string;
		project: StudioProject;
		milestones: StudioMilestone[];
		plan: StudioPlan;
		dateChanges: DateChange[];
		flags: DelayFlag[];
		people: Person[];
		projectPeople: PeopleStudio | null;
		/** The project's history (`GET …/history`), newest first. */
		history?: HistoryEntryStudio[];
		can: string[];
	} = $props();

	let ready = $state(false);
	onMount(() => (ready = true));
	const mutator = useMutator();
	const busy = $derived(mutator.busy);
	// While a save runs, buttons stay focusable (aria-disabled), so focus never jumps to the top.
	const waiting = $derived(busy ? 'true' : undefined);

	const api = $derived(`/api/projects/${id}`);
	const has = (cap: string) => can.includes(cap);

	// ---- the plan
	let planMessage = $state('');
	let warnings = $state<SendResult['warnings']>([]);
	/** Information the last send returned (`no_client_confirmer`), shown while the plan stays Sent. */
	let notices = $state<string[]>([]);
	/** The date the client agrees for a client-facing milestone (what the send and the record show). */
	const due = (m: StudioMilestone) => m.agreed_date ?? m.planned_end;
	/**
	 * The plan's client-facing milestones, or the reason it cannot go to the client yet (said
	 * before any dialog the API would then refuse): a client milestone still on its template dates
	 * (`dates_not_set`), or client dates going backwards in list order (`bad_order`).
	 */
	async function facingOrProblem(verb: string): Promise<StudioMilestone[] | string> {
		// The same first checks the server makes (`check_plan_ready`), said before any dialog.
		if (milestones.length === 0) return errorText(new Response(JSON.stringify({ error: 'empty_plan' }), { status: 422 }));
		if (milestones.filter((m) => m.kind === 'delivery').length !== 1) {
			return errorText(new Response(JSON.stringify({ error: 'delivery_required' }), { status: 422 }));
		}
		if (milestones.some((m) => m.kind !== 'internal' && m.dates_placeholder)) {
			return errorText(new Response(JSON.stringify({ error: 'dates_not_set' }), { status: 422 }));
		}
		const facing = milestones.filter((m) => m.kind !== 'internal');
		const broken = facing.findIndex((m, i) => i > 0 && due(m) < due(facing[i - 1]));
		if (broken > 0) {
			return `${facing[broken].name} is due before ${facing[broken - 1].name}, which comes earlier in the list. Move it up, or change its dates, then ${verb}.`;
		}
		return facing;
	}
	async function sendPlan() {
		if (busy) return;
		const facing = await facingOrProblem('send');
		if (typeof facing === 'string') {
			warnings = [];
			notices = [];
			planMessage = facing;
			return;
		}
		const dates = facing.map((m) => `${m.name}: ${formatDay(due(m))}`);
		const ok = await confirmAction({
			title: plan.plan_status === 'sent' ? 'Send the plan again?' : 'Send the plan to the client?',
			body: 'The client will be asked to confirm these dates:',
			items: dates,
			after: 'Once they confirm, moving a date later needs their approval. Nothing notifies them yet: let them know on WhatsApp.',
			confirmLabel: 'Send plan'
		});
		if (!ok) return;
		planMessage = '';
		warnings = [];
		notices = [];
		const result = await mutator.run<SendResult>(() => sendJson(fetch, 'POST', `${api}/plan/send`), {
			done: (data) =>
				data?.notices?.includes('no_client_confirmer')
					? `Sent. ${noticeText('no_client_confirmer')}`
					: 'Plan ready for the client to confirm. Let them know on WhatsApp.',
			onOk: (data) => {
				warnings = data?.warnings ?? [];
				notices = (data?.notices ?? []).filter((n) => n in NOTICE_TEXT);
			}
		});
		planMessage = messageOf(result, { confirmed: true });
	}

	/** Studio wording for refusals the default sentences phrase for someone else (P-9). */
	const STUDIO_MESSAGES: Record<string, string> = {
		already_confirmed: 'The client has already confirmed this plan. Reload to see it.',
		request_stale: 'The agreed date has changed since this request was made. Send a new request.',
		date_locked:
			'This date is agreed with the client. Moving it, removing the milestone or making it internal needs their approval: send them a request.'
	};
	/** Where a recorded decision can be dated from: the project was created at most a year later (P-1). */
	const recordMin = $derived.by(() => {
		const created = project.created_on;
		return created ? addYears(created, -1) : undefined;
	});
	/**
	 * Record the client's confirmation, agreed outside the portal (from Draft or Sent). The
	 * request carries exactly the dates the dialog showed (and the Sent version): if the plan
	 * changed meanwhile the API refuses it (`409 plan_changed`), the page reloads and says so.
	 */
	async function recordConfirmation() {
		if (busy) return;
		const facing = await facingOrProblem('record');
		if (typeof facing === 'string') {
			warnings = [];
			notices = [];
			planMessage = facing;
			return;
		}
		const version = plan.plan_status === 'sent' ? plan.snapshot?.version : undefined;
		const trigger = document.activeElement as HTMLElement | null;
		planMessage = '';
		warnings = [];
		notices = [];
		await recordDecision({
			title: "Record the client's confirmation",
			summary: 'These dates become agreed:',
			items: facing.map((m) => `${m.name}: ${formatDay(due(m))}`),
			confirmLabel: 'Record confirmation',
			min: recordMin,
			submit: async (agreed) => {
				const result = await mutator.run(
					() =>
						sendJson(fetch, 'POST', `${api}/plan/record-confirmation`, {
							dates: facing.map((m) => ({ milestone_id: m.id, due_date: due(m), name: m.name })),
							version,
							agreed
						}),
					{
						trigger,
						messages: {
							plan_changed: 'The plan changed while you were recording. Check the dates and record again.',
							...STUDIO_MESSAGES
						},
						done: "The client's confirmation is recorded. The agreed dates are locked."
					}
				);
				const outcome = outcomeOf(result);
				// A refusal that closes the dialog (the page reloaded) is told on the page.
				if (!outcome.done && !outcome.keepOpen) planMessage = outcome.message;
				return outcome;
			}
		});
	}
	/** "agreed on a call, Mon 30 Nov 2026": how and when a recorded decision was agreed. */
	const agreedText = (ob: OnBehalfStudio) => `agreed ${viaPhrase(ob.via)}, ${formatDay(ob.agreed_on)}`;
	// One notice per state: a reopened confirmed plan is described by the plan-update line at
	// the top (with what to do), a changed sent plan by this banner; the status line stays short.
	const planBanner = $derived(
		plan.plan_status === 'draft' && plan.ever_sent && !project.plan_update
			? 'The plan changed after it was sent. Send it again so the client can confirm it.'
			: ''
	);
	// Day-off warnings are about the plan that was just sent: they go once it is back to Draft.
	const showWarnings = $derived(warnings.length > 0 && plan.plan_status === 'sent');
	// The no-confirmer notice goes once someone at the client can confirm (an invitation, say).
	const showNotices = $derived(notices.length > 0 && plan.plan_status === 'sent' && !projectPeople?.has_confirmer);
	// A refusal to send is about the plan as it was: any change to the plan clears it.
	$effect(() => {
		void milestones;
		void projectPeople;
		untrack(() => (planMessage = ''));
	});

	// ---- milestones
	const hasDelivery = $derived(milestones.some((m) => m.kind === 'delivery'));
	let newName = $state('');
	let newKind = $state<'review' | 'internal' | 'delivery'>('review');
	let newStart = $state('');
	let newEnd = $state('');
	let addMessage = $state('');
	// Whether the person chose the kind themself: then a reload never changes it under them.
	let kindChosen = $state(false);
	$effect(() => {
		// Offer the final delivery first while the plan has none (only while the kind is untouched).
		if (!hasDelivery && !untrack(() => kindChosen) && untrack(() => newKind) === 'review' && milestones.length > 0)
			newKind = 'delivery';
		// A delivery can no longer be added once the plan has one.
		if (hasDelivery && untrack(() => newKind) === 'delivery') newKind = 'review';
	});
	const addMissing = $derived(
		[!newName.trim() && 'a name', !newStart && 'a start date', !newEnd && 'an end date'].filter(Boolean) as string[]
	);
	const missingText = $derived(
		addMissing.length <= 1 ? addMissing.join('') : `${addMissing.slice(0, -1).join(', ')} and ${addMissing.at(-1)}`
	);
	/**
	 * Ask before a change that takes back what the client was shown: a sent plan goes back to
	 * Draft, a confirmed plan reopens. True when there is nothing to ask or the person agreed.
	 */
	async function confirmPlanChange(what: 'add' | 'move'): Promise<boolean> {
		if (plan.plan_status === 'sent') {
			return confirmAction({
				title: 'Change the plan sent to the client?',
				body:
					what === 'add'
						? 'The client sees this milestone. Adding it takes the plan back to Draft: the client can no longer confirm it, and you need to send it again.'
						: 'The client sees this order. Saving it takes the plan back to Draft: the client can no longer confirm it, and you need to send it again.',
				confirmLabel: what === 'add' ? 'Add and withdraw plan' : 'Save and withdraw plan'
			});
		}
		if (plan.plan_status === 'confirmed' && what === 'add') {
			return confirmAction({
				title: 'Change the confirmed plan?',
				body: 'This milestone joins the plan the client confirmed. The plan reopens and needs sending to the client again.',
				confirmLabel: 'Add and reopen plan'
			});
		}
		return true;
	}

	async function addMilestone(event: SubmitEvent) {
		event.preventDefault();
		if (busy) return;
		// An internal milestone is not part of what the client sees: nothing to ask.
		const asks = newKind !== 'internal' && plan.plan_status !== 'draft';
		if (asks && !(await confirmPlanChange('add'))) return;
		addMessage = '';
		const result = await mutator.run(
			() =>
				sendJson(fetch, 'POST', `${api}/milestones`, {
					name: newName.trim(),
					kind: newKind,
					planned_start: newStart,
					planned_end: newEnd
				}),
			{
				done: 'Milestone added.',
				onOk: () => {
					newName = '';
					// The next milestone starts from the default kind again.
					kindChosen = false;
				}
			}
		);
		addMessage = messageOf(result, { confirmed: asks });
	}
	let orderMessage = $state('');
	async function move(milestoneId: string, direction: -1 | 1, trigger: HTMLElement | null) {
		const ids = milestones.map((m) => m.id);
		const from = ids.indexOf(milestoneId);
		const to = from + direction;
		if (from < 0 || to < 0 || to >= ids.length) return;
		if (busy) return;
		// Moving a client milestone changes what a sent plan shows (the API withdraws it).
		const shown = [milestones[from], milestones[to]].some((m) => m.kind !== 'internal');
		const asks = shown && plan.plan_status === 'sent';
		if (asks && !(await confirmPlanChange('move'))) return;
		[ids[from], ids[to]] = [ids[to], ids[from]];
		orderMessage = '';
		const result = await mutator.run(() => sendJson(fetch, 'POST', `${api}/milestones/reorder`, { ids }), {
			done: 'Order saved.',
			trigger
		});
		orderMessage = messageOf(result, { confirmed: asks });
	}

	// ---- change requests (move an agreed date, or remove / make internal an agreed milestone)
	const agreed = $derived(milestones.filter((m) => m.agreed_date));
	let changeKind = $state<ChangeKind>('move');
	let changeMilestone = $state('');
	let changeTo = $state('');
	let changeReason = $state('');
	let changeMessage = $state('');
	/** Ask the client in the portal, or record a change they already agreed outside it. */
	let changeModeChoice = $state<'ask' | 'record' | null>(null);
	// Recording a decision for the client (Plan 3B); the one-step agreed change also needs the
	// right to ask for one.
	const canRecord = $derived(has('client_decision.record'));
	const canRecordChange = $derived(canRecord && has('date_change.request'));
	// Recording from Draft also needs the right to send (D7); from Sent it needs only the right to record.
	const canRecordConfirmation = $derived(canRecord && (plan.plan_status === 'sent' || has('plan.send')));
	// Nobody at the client can sign in to approve (only known to people who see the client's
	// people): then the form starts on "record it", since a request would wait for no one (P-8).
	const noConfirmer = $derived(!!projectPeople && !projectPeople.has_confirmer);
	const changeMode = $derived(changeModeChoice ?? (noConfirmer && canRecordChange ? 'record' : 'ask'));
	let changeForm: HTMLElement | undefined = $state();
	const pendingFor = (milestoneId: string) =>
		dateChanges.find((c) => c.status === 'pending' && c.milestone_id === milestoneId);
	// The final delivery can only be moved, never removed or made internal; a milestone with a
	// request already waiting for the client is not offered again (request_pending).
	const changeChoices = $derived(
		agreed.filter((m) => !pendingFor(m.id) && (changeKind === 'move' || m.kind !== 'delivery'))
	);
	// While the client is confirming a sent plan nothing can be asked for (plan_sent).
	const planSent = $derived(plan.plan_status === 'sent');
	/** A notice's sentence: "here" only when this person can record the client's decision (P-9). */
	const noticeText = (code: string) => (canRecordConfirmation ? NOTICE_TEXT : NOTICE_TEXT_PLAIN)[code] ?? '';
	const CHANGE_MESSAGES: Record<string, string> = {
		dates_out_of_order:
			'That date would put this milestone after a later client milestone (or before an earlier one). Pick a date that keeps them in order.'
	};
	async function askToMove(milestoneId: string, kind: ChangeKind = 'move') {
		changeKind = kind;
		changeMilestone = milestoneId;
		changeMessage = '';
		// The form shows the field for this kind (the date only for a move) once it has rendered.
		await tick();
		changeForm?.scrollIntoView({ block: 'center' });
		changeForm
			?.querySelector<HTMLInputElement>(kind === 'move' ? 'input[type=date]' : 'input[name=reason]')
			?.focus();
	}
	const changeReady = $derived(!!changeMilestone && (changeKind !== 'move' || !!changeTo) && !!changeReason.trim());
	async function submitChange(event: SubmitEvent) {
		event.preventDefault();
		if (busy) return;
		if (changeMode === 'record' && canRecordChange) return recordChange();
		if (changeKind !== 'move') {
			const m = milestones.find((x) => x.id === changeMilestone);
			const name = m?.name ?? 'this milestone';
			const ok = await confirmAction({
				title: changeKind === 'remove' ? `Ask the client to remove “${name}”?` : `Ask the client to make “${name}” internal?`,
				body:
					changeKind === 'remove'
						? `Its date is agreed with the client, so it stays in the plan until they approve. If they approve, it is removed (with its tasks) and the plan reopens: you then send it to them again to confirm.`
						: `Its date is agreed with the client, so nothing changes until they approve. If they approve, it becomes internal, its agreed date goes, and the plan reopens: you then send it to them again to confirm.`,
				confirmLabel: 'Send request'
			});
			if (!ok) return;
		}
		const confirmed = changeKind !== 'move';
		changeMessage = '';
		const to = changeTo;
		const result = await mutator.run<{ warning?: string }>(
			() =>
				sendJson(fetch, 'POST', `${api}/date-changes`, {
					milestone_id: changeMilestone,
					kind: changeKind,
					to_date: changeKind === 'move' ? changeTo : undefined,
					reason: changeReason.trim()
				}),
			{
				messages: CHANGE_MESSAGES,
				done: (body) =>
					body?.warning
						? `Request ready for the client to decide. Let them know on WhatsApp. Note: ${formatDay(to)} is ${body.warning === 'holiday' ? 'a holiday' : 'not a working day'}.`
						: 'Request ready for the client to decide. Let them know on WhatsApp.',
				onOk: () => {
					changeReason = '';
					changeTo = '';
					changeKind = 'move';
				}
			}
		);
		changeMessage = messageOf(result, { confirmed });
	}
	/**
	 * What a decision does, in the words the client's own dialog uses: the summary of the record
	 * dialog for an approval or a decline.
	 */
	function decisionEffect(kind: ChangeKind, name: string, from: string, to: string | null | undefined, approve: boolean): string {
		if (kind === 'remove') {
			return approve
				? `${name} (agreed for ${formatDay(from)}) comes off the plan. The plan reopens: you then send it to the client again to confirm.`
				: `${name} stays in the plan on ${formatDay(from)}.`;
		}
		if (kind === 'make_internal') {
			return approve
				? `${name} becomes studio work: it no longer has a date agreed with the client (it was ${formatDay(from)}). The plan reopens: you then send it to the client again to confirm.`
				: `${name} stays on ${formatDay(from)}, as agreed.`;
		}
		return approve
			? `${name} moves from ${formatDay(from)} to ${formatDay(to)}. This becomes the agreed date.`
			: `${name} stays on ${formatDay(from)}. The new date is not agreed.`;
	}
	const DECIDE_MESSAGES: Record<string, string> = {
		dates_out_of_order:
			'The plan changed since this was asked: the new date would now be out of order with the other dates. Record a decline, or withdraw the request.'
	};
	/** Record the client's approval or decline of a waiting request, agreed outside the portal. */
	async function recordDecide(c: DateChange, approve: boolean) {
		if (busy) return;
		const trigger = document.activeElement as HTMLElement | null;
		changeMessage = '';
		await recordDecision({
			title: approve ? "Record the client's approval" : "Record the client's decline",
			summary: decisionEffect(c.kind as ChangeKind, c.milestone_name, c.from_date, c.to_date, approve),
			confirmLabel: approve ? 'Record approval' : 'Record decline',
			min: recordMin,
			submit: async (agreed) => {
				const result = await mutator.run(
					() => sendJson(fetch, 'POST', `/api/date-changes/${c.id}/record-decision`, { approve, agreed }),
					{
						trigger,
						messages: { ...DECIDE_MESSAGES, ...STUDIO_MESSAGES },
						done: approve ? "The client's approval is recorded." : "The client's decline is recorded."
					}
				);
				const outcome = outcomeOf(result);
				if (!outcome.done && !outcome.keepOpen) changeMessage = outcome.message;
				return outcome;
			}
		});
	}
	/** Record a change the client agreed before it was ever asked in the portal (request and approval at once). */
	async function recordChange() {
		const m = milestones.find((x) => x.id === changeMilestone);
		if (!m?.agreed_date) return;
		const kind = changeKind;
		const to = kind === 'move' ? changeTo : undefined;
		const reason = changeReason.trim();
		const trigger = document.activeElement as HTMLElement | null;
		changeMessage = '';
		await recordDecision({
			title: 'Record a change the client agreed',
			summary: decisionEffect(kind, m.name, m.agreed_date, to, true),
			items: [`Reason the client reads in their history: ${reason}`],
			confirmLabel: 'Record approval',
			min: recordMin,
			submit: async (agreed) => {
				const result = await mutator.run<{ warning?: string | null }>(
					() =>
						sendJson(fetch, 'POST', `${api}/date-changes/record`, {
							milestone_id: m.id,
							kind,
							to_date: to,
							reason,
							agreed
						}),
					{
						trigger,
						messages: { ...CHANGE_MESSAGES, ...STUDIO_MESSAGES },
						done: (body) =>
							body?.warning && to
								? `The agreed change is recorded. Note: ${formatDay(to)} is ${body.warning === 'holiday' ? 'a holiday' : 'not a working day'}.`
								: 'The agreed change is recorded.',
						onOk: () => {
							changeReason = '';
							changeTo = '';
							changeKind = 'move';
							changeModeChoice = null;
						}
					}
				);
				const outcome = outcomeOf(result);
				if (!outcome.done && !outcome.keepOpen) changeMessage = outcome.message;
				return outcome;
			}
		});
	}
	/** One line saying what a request asks for. */
	function asked(c: DateChange): string {
		if (c.kind === 'remove') return `remove it (agreed for ${formatDay(c.from_date)})`;
		if (c.kind === 'make_internal') return `make it internal (agreed for ${formatDay(c.from_date)})`;
		return `${formatDay(c.from_date)} → ${formatDay(c.to_date)}`;
	}
	async function withdrawChange(c: DateChange) {
		if (busy) return;
		const ok = await confirmAction({
			title: 'Withdraw this request?',
			body:
				c.kind === 'move'
					? `${c.milestone_name}: the request to move ${formatDay(c.from_date)} to ${formatDay(c.to_date)} is cancelled and the agreed date stays.`
					: `${c.milestone_name}: the request to ${c.kind === 'remove' ? 'remove it' : 'make it internal'} is cancelled and it stays as agreed.`,
			confirmLabel: 'Withdraw request',
			danger: true
		});
		if (!ok) return;
		changeMessage = '';
		changeMessage = messageOf(
			await mutator.run(() => sendJson(fetch, 'POST', `/api/date-changes/${c.id}/withdraw`), {
				done: 'Request withdrawn.'
			}),
			{ confirmed: true }
		);
	}
	const STATUS_WORD: Record<string, string> = {
		pending: 'Waiting for the client',
		approved: 'Approved by the client',
		declined: 'Declined by the client (original date kept)',
		withdrawn: 'Withdrawn'
	};
	/** The status chip: a decision the studio recorded says it was made for the client. */
	function statusWord(c: DateChange): string {
		if (c.on_behalf && c.status === 'approved') return 'Approved for the client';
		if (c.on_behalf && c.status === 'declined') return 'Declined for the client (original date kept)';
		return STATUS_WORD[c.status] ?? c.status;
	}

	// ---- delay flags
	let flagMilestone = $state('');
	let flagExpected = $state('');
	let flagArrived = $state('');
	let flagNote = $state('');
	let flagMessage = $state('');
	async function addFlag(event: SubmitEvent) {
		event.preventDefault();
		flagMessage = '';
		const result = await mutator.run(
			() =>
				sendJson(fetch, 'POST', `${api}/delay-flags`, {
					milestone_id: flagMilestone || undefined,
					expected_on: flagExpected,
					arrived_on: flagArrived,
					note: flagNote.trim()
				}),
			{ done: 'Delay recorded.', onOk: () => void (flagNote = '') }
		);
		flagMessage = messageOf(result);
	}

	// ---- studio note: an untouched note follows what another producer saved.
	const noteCopy = fieldCopy(() => ({ body: project.studio_note?.body ?? '' }));
	let noteMessage = $state('');
	async function saveNote(event?: SubmitEvent, text = noteCopy.draft.body.trim()) {
		event?.preventDefault();
		noteMessage = '';
		const result = await mutator.run(() => sendJson(fetch, 'PUT', `${api}/note`, { body: text }), {
			done: text ? 'Note saved.' : 'Note cleared.'
		});
		// Saved: the field shows what the client sees (trimmed). Refused or skipped: keep the typing.
		if (result.status === 'ok') noteCopy.reset();
		noteMessage = messageOf(result);
	}
</script>

<p><a class="back" href="/">← All projects</a></p>
<div class="head">
	<div class="title-block">
		<h1>{project.name}</h1>
		<p class="muted">{project.code} · {project.client_company_name}{project.job_type ? ` · ${project.job_type}` : ''}</p>
	</div>
	<div class="badges">
		<HealthBadge health={project.health} />
		<TurnBadge turn={project.turn} />
		<span class="muted" data-testid="rounds-used">{roundsUsedLine(project)}</span>
		{#if project.client_overdue_days}
			<span class="overdue" data-testid="client-overdue"
				><span aria-hidden="true">⚠ </span>Client · {project.client_overdue_days}
				{project.client_overdue_days === 1 ? 'day' : 'days'} overdue</span
			>
		{/if}
		<span>{project.delivery_date ? `Delivery ${formatDay(project.delivery_date)}` : 'No delivery date yet'}</span>
	</div>
</div>
<StageSteps stage={project.stage} />
<nav class="media-link" aria-label="Project files">
	{#if has('version.view_internal') || has('version.view_shared')}
		<a href="/projects/{id}/versions" data-testid="versions-link">Versions and review</a>
	{/if}
	<a href="/projects/{id}/brief">Brief and references</a>
	<a href="/projects/{id}/delivery">Final delivery</a>
</nav>
{#if project.plan_update}
	<p class="plan-update" data-testid="plan-update">
		{project.plan_update === 'not_sent'
			? 'Plan update not sent yet: the client still sees the plan they confirmed. Send the update so they can confirm the changes.'
			: 'Plan update waiting for the client to confirm.'}
	</p>
{/if}

<ProjectSettings {project} canEdit={has('project.edit')} canArchive={has('project.archive')} {ready} />

<ReviewSummary projectId={id} audience="studio" {can} archived={project.archived} />

<section class="card" aria-label="Plan">
	<h2>Plan</h2>
	{#if planBanner}
		<p class="banner" role="status">{planBanner}</p>
	{/if}
	<p data-testid="plan-status">
		{#if plan.plan_status === 'draft'}
			{plan.ever_sent ? 'Draft.' : 'Draft: not shown to the client yet.'}
		{:else if plan.plan_status === 'sent'}
			Sent{plan.snapshot ? ` on ${formatInstant(plan.snapshot.sent_at)}` : ''}: waiting for the client to confirm.
		{:else if plan.snapshot?.on_behalf}
			Confirmed for the client by {plan.snapshot.on_behalf.recorded_by.name}
			{plan.snapshot.confirmed_at ? `on ${formatInstant(plan.snapshot.confirmed_at)}` : ''}
			· {agreedText(plan.snapshot.on_behalf)}. Agreed dates are locked.
		{:else}
			Confirmed{plan.snapshot?.confirmed_by ? ` by ${plan.snapshot.confirmed_by.name}` : ''}
			{plan.snapshot?.confirmed_at ? `on ${formatInstant(plan.snapshot.confirmed_at)}` : ''}. Agreed dates are locked.
		{/if}
	</p>
	{#if plan.plan_status === 'confirmed' && plan.snapshot?.on_behalf}
		<p class="muted small" data-testid="plan-record-note">Note for the record: “{plan.snapshot.on_behalf.note}”</p>
	{/if}
	{#if plan.plan_status !== 'confirmed' && (has('plan.send') || canRecordConfirmation)}
		<p class="plan-actions">
			{#if has('plan.send')}
				<button type="button" class="btn" disabled={!ready} aria-disabled={waiting} onclick={sendPlan}>
					{plan.plan_status === 'sent' ? 'Send again' : 'Send plan to client'}
				</button>
			{/if}
			{#if canRecordConfirmation}
				<button type="button" class="btn secondary" disabled={!ready} aria-disabled={waiting} onclick={recordConfirmation}>
					Record the client's confirmation
				</button>
			{/if}
		</p>
	{/if}
	{#if plan.plan_status !== 'confirmed' && noConfirmer && canRecordConfirmation}
		<p class="hint" data-testid="record-nudge">
			Nobody at the client can sign in to confirm yet. When they agree to the dates outside the portal, record their confirmation here, or invite someone below.
		</p>
	{/if}
	<FormMessage message={planMessage} />
	{#if showNotices}
		{#each notices as n (n)}
			<p class="banner" role="status" data-testid="send-notice">Sent. {noticeText(n)}</p>
		{/each}
	{/if}
	{#if showWarnings}
		<div class="banner" role="status">
			<p>Sent. Check these dates:</p>
			<ul>
				{#each warnings as w (w.milestone_id)}
					<li>{w.name}: {formatDay(w.date)} is {w.reason === 'holiday' ? 'a holiday' : 'not a working day'}.</li>
				{/each}
			</ul>
		</div>
	{/if}
</section>

{#if projectPeople}
	<ProjectPeople
		projectId={id}
		people={projectPeople}
		studio={true}
		decisionWaits={plan.plan_status === 'sent' || dateChanges.some((c) => c.status === 'pending')}
		{canRecord}
	/>
{/if}

<section class="card note" aria-label="Studio note">
	<h2>Note to the client</h2>
	{#if has('studio_note.post')}
		<form onsubmit={saveNote} oninput={() => (noteMessage = '')} novalidate>
			<label for="note" class="muted">One line the client sees on their project page</label>
			<div class="inline">
				<input id="note" class="field" type="text" maxlength="200" bind:value={noteCopy.draft.body} />
				<button type="submit" class="btn secondary" disabled={!ready} aria-disabled={waiting}>Save note</button>
				<button
					type="button"
					class="btn secondary"
					disabled={!ready || !project.studio_note}
					aria-disabled={waiting}
					onclick={() => void saveNote(undefined, '')}>Clear</button
				>
			</div>
			<p class="hint">{noteCopy.draft.body.length}/200</p>
			<FormMessage message={noteMessage} />
		</form>
	{:else}
		<p>{project.studio_note?.body ?? 'No note.'}</p>
	{/if}
</section>

<section aria-label="Milestones">
	<h2>Milestones</h2>
	<FormMessage message={orderMessage} />
	<div class="stack">
		{#each milestones as m, i (m.id)}
			<MilestoneCard
				milestone={m}
				projectId={id}
				{people}
				{can}
				{ready}
				planStatus={plan.plan_status}
				isFirst={i === 0}
				isLast={i === milestones.length - 1}
				onmove={move}
				onrequest={askToMove}
				onwithdraw={withdrawChange}
				onrecord={recordDecide}
				pending={pendingFor(m.id)}
			/>
		{/each}
		{#if milestones.length === 0}
			<p class="muted">No milestones yet. Add them below, ending with the final delivery.</p>
		{/if}
	</div>

	{#if has('milestone.edit')}
		<form class="card add" onsubmit={addMilestone} oninput={() => (addMessage = '')} onchange={() => (addMessage = '')} novalidate>
			<h3>Add a milestone</h3>
			<div class="fields">
				<label>New milestone name <input class="field" type="text" maxlength="120" bind:value={newName} /></label>
				<label>New milestone kind
					<select class="field" bind:value={newKind} onchange={() => (kindChosen = true)}>
						<option value="review">Client review</option>
						<option value="internal">Internal</option>
						{#if !hasDelivery}<option value="delivery">Final delivery</option>{/if}
					</select>
				</label>
				<label>New milestone starts <input class="field" type="date" bind:value={newStart} /></label>
				<label>New milestone ends <input class="field" type="date" bind:value={newEnd} /></label>
			</div>
			{#if newKind === 'internal'}
				<p class="hint" data-testid="internal-hint">Clients see this name and its status.</p>
			{/if}
			{#if !hasDelivery}
				<p class="hint">The plan still needs its final delivery milestone before it can be sent.</p>
			{/if}
			<FormMessage message={addMessage} />
			<p><button class="btn" type="submit" disabled={!ready || addMissing.length > 0} aria-disabled={waiting}>Add milestone</button></p>
			{#if addMissing.length > 0}
				<p class="hint">Fill in {missingText} to add it.</p>
			{/if}
		</form>
	{/if}
</section>

<section class="card" aria-label="Date changes" bind:this={changeForm}>
	<h2>Date changes</h2>
	<p class="muted">
		Agreed dates only move with the client's approval, given here or recorded by the studio. A milestone with an
		agreed date is removed or made internal only with their approval too; until then it stays as agreed.
	</p>
	{#if dateChanges.length === 0}
		<p class="muted">No requests yet.</p>
	{:else}
		<ul class="plain">
			{#each dateChanges as c (c.id)}
				<li data-testid="date-change">
					<div>
						<strong>{c.milestone_name}</strong>: {asked(c)}
						<span class="chip chip-{c.status}">{statusWord(c)}</span>
					</div>
					<div class="muted small">
						“{c.reason}” — asked {c.requested_by ? `by ${c.requested_by.name} ` : ''}on {formatInstant(c.requested_at)}
						{#if c.decided_at}
							{#if c.status === 'withdrawn'}
								· withdrawn {c.decided_by ? `by ${c.decided_by.name} ` : ''}on {formatInstant(c.decided_at)}
							{:else if c.on_behalf}
								· {c.status} for the client by {c.on_behalf.recorded_by.name} · {agreedText(c.on_behalf)}
							{:else}
								· {c.status} by the client{c.decided_by ? ` (${c.decided_by.name})` : ''} on {formatInstant(c.decided_at)}
							{/if}
						{/if}
					</div>
					{#if c.on_behalf}<div class="muted small">Note for the record: “{c.on_behalf.note}”</div>{/if}
					{#if c.decision_note}<div class="muted small">Client's note: “{c.decision_note}”</div>{/if}
					{#if c.status === 'pending' && (has('date_change.request') || canRecord)}
						<p class="withdraw">
							{#if canRecord}
								<!-- Approving waits for a sent plan to be confirmed (the API refuses it: plan_sent). -->
								{#if !planSent}
									<button type="button" class="btn secondary small" disabled={!ready} aria-disabled={waiting} aria-label="Record client's approval for {c.milestone_name}" onclick={() => recordDecide(c, true)}>Record client's approval</button>
								{:else}
									<span class="muted small" data-testid="approve-wait">
										The plan is with the client to confirm first. You can record their approval once it is confirmed; a decline can be recorded now.
									</span>
								{/if}
								<button type="button" class="btn secondary small" disabled={!ready} aria-disabled={waiting} aria-label="Record client's decline for {c.milestone_name}" onclick={() => recordDecide(c, false)}>Record client's decline</button>
							{/if}
							{#if has('date_change.request')}
								<button type="button" class="btn secondary small" disabled={!ready} aria-disabled={waiting} aria-label="Withdraw request for {c.milestone_name}" onclick={() => withdrawChange(c)}>Withdraw request</button>
							{/if}
						</p>
					{/if}
				</li>
			{/each}
		</ul>
	{/if}
	{#if has('date_change.request') && agreed.length > 0 && planSent}
		<p class="hint" data-testid="request-wait">
			The plan is with the client to confirm. You can ask them for a change once they confirm it.
		</p>
		<FormMessage message={changeMessage} />
	{:else if has('date_change.request') && agreed.length > 0}
		<form onsubmit={submitChange} oninput={() => (changeMessage = '')} onchange={() => (changeMessage = '')} novalidate>
			<h3>{canRecordChange ? 'Change an agreed date' : 'Ask the client to approve a change'}</h3>
			{#if canRecordChange}
				<fieldset class="mode">
					<legend>How the client approves it</legend>
					<label class="choice">
						<input type="radio" name="change-mode" value="ask" checked={changeMode === 'ask'} onchange={() => (changeModeChoice = 'ask')} />
						Ask the client in the portal
					</label>
					<label class="choice">
						<input type="radio" name="change-mode" value="record" checked={changeMode === 'record'} onchange={() => (changeModeChoice = 'record')} />
						They already agreed: record it
					</label>
				</fieldset>
			{/if}
			<div class="fields">
				<label>What to ask
					<select
						class="field"
						bind:value={changeKind}
						onchange={() => {
							if (!changeChoices.some((m) => m.id === changeMilestone)) changeMilestone = '';
						}}
					>
						<option value="move">Move the agreed date</option>
						<option value="remove">Remove the milestone</option>
						<option value="make_internal">Make it internal</option>
					</select>
				</label>
				<label>Milestone
					<select class="field" bind:value={changeMilestone}>
						<option value="">Choose…</option>
						{#each changeChoices as m (m.id)}
							<option value={m.id}>{m.name} (agreed {formatDay(m.agreed_date)})</option>
						{/each}
					</select>
				</label>
				{#if changeKind === 'move'}
					<label>New date <input class="field" type="date" bind:value={changeTo} /></label>
				{/if}
				<label>Reason for the client <input class="field" type="text" name="reason" maxlength="500" bind:value={changeReason} /></label>
			</div>
			{#if noConfirmer && canRecordChange && changeModeChoice === null}
				<p class="hint" data-testid="record-default-hint">
					Nobody at the client can sign in to approve, so this starts on "They already agreed: record it". Switch to the other option to ask them in the portal anyway.
				</p>
			{/if}
			{#if changeMode === 'record' && canRecordChange}
				<p class="hint">
					Records the client's approval of this change, with how and when they agreed. It takes effect at once.
				</p>
			{:else if changeKind !== 'move'}
				<p class="hint">
					The client must approve this. Until they do, the milestone stays in the plan with its agreed date.
				</p>
			{:else}
				<p class="hint" data-testid="request-move-effect">When the client agrees, the milestone's end moves to the new date.</p>
			{/if}
			<FormMessage message={changeMessage} />
			<p>
				<button class="btn" type="submit" disabled={!ready || !changeReady} aria-disabled={waiting}>
					{changeMode === 'record' && canRecordChange ? 'Record agreed change' : 'Send request'}
				</button>
			</p>
			{#if !changeReady}
				<p class="hint">
					Choose the milestone{changeKind === 'move' ? ', the new date' : ''} and a short reason for the client.
				</p>
			{/if}
		</form>
	{:else}
		<FormMessage message={changeMessage} />
	{/if}
</section>

<section class="card" aria-label="History">
	<h2>History</h2>
	<p class="muted">What the client decided, or the studio recorded for them, and the finals released or taken back.</p>
	<History entries={history} audience="studio" />
	<!-- Plan 8 H3: the full history with its CSV and PDF export. -->
	{#if has('history.export')}
		<p><a class="history-link" href="/projects/{id}/history" data-testid="decision-history-link">Decision history →</a></p>
	{/if}
</section>

{#if has('delay_flag.view')}
	<section class="card" aria-label="Client delays">
		<h2>Client delays</h2>
		<p class="muted">Only the studio sees this. Nothing moves by itself; you decide whether to ask for a new date.</p>
		{#if flags.length === 0}
			<p class="muted">No delays recorded.</p>
		{:else}
			<ul class="plain">
				{#each flags as f (f.id)}
					<li data-testid="delay-flag">
						<strong>{f.milestone_name ?? 'General'}</strong>: expected {formatDay(f.expected_on)}, arrived
						{formatDay(f.arrived_on)} ({f.days_late} {f.days_late === 1 ? 'day' : 'days'} late)
						{#if f.note}<span class="muted"> — {f.note}</span>{/if}
					</li>
				{/each}
			</ul>
		{/if}
		{#if has('date_change.request')}
			<form onsubmit={addFlag} oninput={() => (flagMessage = '')} onchange={() => (flagMessage = '')} novalidate>
				<h3>Flag a client delay</h3>
				<div class="fields">
					<label>Related milestone
						<select class="field" bind:value={flagMilestone}>
							<option value="">None</option>
							{#each milestones as m (m.id)}
								<option value={m.id}>{m.name}</option>
							{/each}
						</select>
					</label>
					<label>Expected on <input class="field" type="date" bind:value={flagExpected} /></label>
					<label>Arrived on <input class="field" type="date" bind:value={flagArrived} /></label>
					<label>Note <input class="field" type="text" maxlength="500" bind:value={flagNote} /></label>
				</div>
				<FormMessage message={flagMessage} />
				<p><button class="btn secondary" type="submit" disabled={!ready || !flagExpected || !flagArrived} aria-disabled={waiting}>Record delay</button></p>
				{#if !flagExpected || !flagArrived}<p class="hint">Fill in when it was expected and when it arrived.</p>{/if}
			</form>
		{/if}
	</section>
{/if}

<style>
	.media-link {
		display: flex;
		flex-wrap: wrap;
		gap: 0 var(--space-5);
		margin: var(--space-3) 0;
	}
	.media-link a {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
		color: var(--accent);
		font-weight: 600;
	}
	.head {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		gap: var(--space-4);
	}
	.title-block {
		min-width: 0;
		flex: 1 1 20rem;
	}
	.badges {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-4);
		align-items: center;
	}
	.back {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
	}
	section {
		margin-top: var(--space-5);
	}
	.stack {
		display: grid;
		gap: var(--space-4);
	}
	.inline {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
	}
	.inline .field {
		flex: 1;
		min-width: 12rem;
	}
	.plan-update {
		border-left: 3px solid var(--warning);
		padding-left: var(--space-3);
	}
	.banner {
		border: 1px solid var(--warning);
		color: var(--warning);
		border-radius: var(--radius-input);
		padding: var(--space-3) var(--space-4);
	}
	.fields {
		display: grid;
		gap: var(--space-3);
		grid-template-columns: repeat(auto-fit, minmax(12rem, 1fr));
	}
	label {
		display: grid;
		gap: var(--space-1);
		font-size: 0.85rem;
		color: var(--text-2);
	}
	.plain {
		list-style: none;
		padding: 0;
		margin: 0 0 var(--space-4);
		display: grid;
		gap: var(--space-3);
	}
	.chip {
		font-size: 0.8rem;
		padding: 1px var(--space-3);
		border: 1px solid currentColor;
		border-radius: 999px;
		margin: 0 var(--space-2);
	}
	.chip-pending {
		color: var(--client);
	}
	.chip-approved {
		color: var(--success);
	}
	.chip-declined {
		color: var(--danger);
	}
	.small {
		font-size: 0.85rem;
	}
	h3 {
		font-size: 1rem;
		margin-top: var(--space-4);
	}
	.withdraw,
	.plan-actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin: var(--space-2) 0 0;
	}
	.mode {
		border: 0;
		padding: 0;
		margin: 0 0 var(--space-3);
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-5);
	}
	.mode legend {
		font-size: 0.85rem;
		color: var(--text-2);
		margin-bottom: var(--space-1);
	}
	.choice {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 44px;
		font-size: 0.95rem;
		color: var(--text);
	}
	.add {
		margin-top: var(--space-4);
	}
</style>
