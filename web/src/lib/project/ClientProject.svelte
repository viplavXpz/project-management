<script lang="ts">
	import { onMount } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import HealthBadge from '$lib/components/HealthBadge.svelte';
	import StageSteps from '$lib/components/StageSteps.svelte';
	import { STATUS_LABEL, formatDay, formatInstant, istToday } from '$lib/format';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import History from './History.svelte';
	import { dayText, viaPhrase } from './history';
	import ProjectPeople from './ProjectPeople.svelte';
	import ReviewSummary from './ReviewSummary.svelte';
	import { api } from '$lib/api/client';
	import { clientActions, type ReviewStateClient } from './review-summary';
	import type {
		ClientMilestone,
		ClientPlan,
		ClientProject,
		DateChange,
		HistoryEntryClient,
		HistoryTrace,
		PeopleClient
	} from './types';

	let {
		id,
		project,
		milestones,
		plan,
		dateChanges,
		projectPeople,
		history,
		can
	}: {
		id: string;
		project: ClientProject;
		milestones: ClientMilestone[];
		plan: ClientPlan;
		dateChanges: DateChange[];
		projectPeople: PeopleClient | null;
		/** What was decided on this project, newest first (`GET …/history`). */
		history: HistoryEntryClient[];
		can: string[];
	} = $props();

	let ready = $state(false);
	onMount(() => (ready = true));
	const mutator = useMutator();
	const busy = $derived(mutator.busy);
	const waiting = $derived(busy ? 'true' : undefined);
	let message = $state('');
	let notes = $state<Record<string, string>>({});

	const awaitingPlan = $derived(plan.plan_status === 'sent' && !!plan.snapshot);
	const pending = $derived(dateChanges.filter((c) => c.status === 'pending'));
	// Plan 4 Slice D: the reviews waiting on the client join "Your action".
	let review = $state<ReviewStateClient | null>(null);
	const reviewActions = $derived(
		review && !project.archived ? clientActions(id, review.milestones, review.powers, istToday()) : []
	);
	onMount(async () => {
		try {
			const res = await api(fetch, `/api/projects/${encodeURIComponent(id)}/review`);
			if (res.ok) review = (await res.json()) as ReviewStateClient;
		} catch {
			// Extra information: "Your action" keeps the plan and date items.
		}
	});
	const needsYou = $derived(awaitingPlan || pending.length > 0 || reviewActions.length > 0);
	// Whether anything waiting is something this person can do themself.
	const canActOnSomething = $derived(
		(awaitingPlan && can.includes('plan.confirm')) ||
			(pending.length > 0 && can.includes('date_change.decide')) ||
			reviewActions.length > 0
	);
	let working = $state('');
	const canConfirm = $derived(can.includes('plan.confirm'));
	const canDecide = $derived(can.includes('date_change.decide'));
	// A plan the studio confirmed for the client: how and when they agreed, and the note (verbatim).
	const recorded = $derived(plan.plan_status === 'confirmed' ? (plan.snapshot?.on_behalf ?? null) : null);
	const planDates = $derived((plan.snapshot?.milestones ?? []).filter((m) => m.kind !== 'internal'));
	// "Now": the first milestone that is not finished.
	const currentId = $derived(milestones.find((m) => m.status !== 'done')?.id);

	/** Run a decision; a refusal (already decided, plan changed…) reloads so the page shows now. */
	async function act(fn: () => Promise<Response>, done: string) {
		message = '';
		const result = await mutator.run(fn, { done, messages: DECIDE_MESSAGES });
		working = '';
		// Every decision here was confirmed in a dialog first.
		message = messageOf(result, { confirmed: true });
	}

	async function confirmPlan() {
		if (busy) return;
		const ok = await confirmAction({
			title: 'Confirm the plan?',
			body: 'These dates become agreed. After this, the studio needs your approval to move any of them later.',
			confirmLabel: 'Confirm plan'
		});
		if (!ok) return;
		working = 'confirm';
		await act(
			() => sendJson(fetch, 'POST', `/api/projects/${id}/plan/confirm`, { version: plan.snapshot?.version }),
			'Thank you. The plan is confirmed and the dates are agreed.'
		);
	}

	/** The dialog for approving or declining one request, worded for what it asks. */
	function decision(c: DateChange, approve: boolean) {
		const name = c.milestone_name;
		if (c.kind === 'remove') {
			return approve
				? {
						title: `Approve removing “${name}”?`,
						body: `${name} (agreed for ${formatDay(c.from_date)}) comes off the plan. The studio then sends you the updated plan to confirm.`,
						confirmLabel: 'Approve removal'
					}
				: {
						title: `Keep “${name}”?`,
						body: `${name} stays in the plan on ${formatDay(c.from_date)}. The studio will be in touch.`,
						confirmLabel: 'Decline',
						danger: true
					};
		}
		if (c.kind === 'make_internal') {
			return approve
				? {
						title: `Approve making “${name}” internal?`,
						body: `${name} becomes studio work: it no longer has a date agreed with you (it was ${formatDay(c.from_date)}). The studio then sends you the updated plan to confirm.`,
						confirmLabel: 'Approve change'
					}
				: {
						title: `Keep “${name}” as agreed?`,
						body: `${name} stays on ${formatDay(c.from_date)}. The studio will be in touch.`,
						confirmLabel: 'Decline',
						danger: true
					};
		}
		return approve
			? {
					title: 'Approve the new date?',
					body: `${name} moves from ${formatDay(c.from_date)} to ${formatDay(c.to_date)}. This becomes the agreed date.`,
					confirmLabel: 'Approve new date'
				}
			: {
					title: 'Decline the new date?',
					body: `${name} stays on ${formatDay(c.from_date)}. The studio will be in touch.`,
					confirmLabel: 'Decline',
					danger: true
				};
	}

	/** What the studio withdrew leaves a line in the history (P-11), when the API lists it. */
	const traces = $derived.by((): HistoryTrace[] =>
		dateChanges
			.filter((c) => c.status === 'withdrawn' && c.decided_at)
			.map((c) => ({
				id: `withdrawn-${c.id}`,
				day: istToday(new Date(c.decided_at!)),
				text:
					c.kind === 'move'
						? `The studio withdrew its request to move ${c.milestone_name} from ${dayText(c.from_date)} to ${c.to_date ? dayText(c.to_date) : ''}`.trimEnd()
						: `The studio withdrew its request to ${c.kind === 'remove' ? 'remove' : 'make studio-only'} ${c.milestone_name}`
			}))
	);

	/** Wording for refusals the default sentences phrase for the studio (P-9). */
	const DECIDE_MESSAGES: Record<string, string> = {
		already_confirmed: 'This plan has already been confirmed. Reload the page to see it.',
		request_stale: 'The date this request asked about has changed since. The studio can send you a new request.',
		already_decided: 'This request has already been decided. Reload the page to see how.',
		date_locked: 'This date is agreed. Changing it needs your approval: the studio sends you a request.',
		plan_sent: 'Please confirm the plan first; then you can decide this request.',
		dates_out_of_order:
			'The plan changed since this was asked: the new date would now be out of order with the other dates. Decline it, or ask the studio.'
	};

	async function decide(change: DateChange, approve: boolean) {
		if (busy) return;
		const ok = await confirmAction(decision(change, approve));
		if (!ok) return;
		working = change.id;
		const done =
			change.kind === 'move'
				? approve
					? 'Thank you. The new date is agreed.'
					: 'Thank you. The original date stays.'
				: approve
					? 'Thank you. The change is approved.'
					: `Thank you. ${change.milestone_name} stays as agreed.`;
		await act(
			() =>
				sendJson(fetch, 'POST', `/api/date-changes/${change.id}/decide`, {
					approve,
					note: notes[change.id]?.trim() || undefined
				}),
			done
		);
	}

	function heading(c: DateChange): string {
		if (c.kind === 'remove') return `The studio asks to remove ${c.milestone_name}`;
		if (c.kind === 'make_internal') return `The studio asks to make ${c.milestone_name} internal`;
		return 'The studio asks to move a date';
	}

</script>

<p><a class="back" href="/">← All projects</a></p>
<div class="head">
	<h1>{project.name}</h1>
	<div class="badges">
		<HealthBadge health={project.health} />
		<span>{project.delivery_date ? `Delivery ${formatDay(project.delivery_date)}` : 'Delivery date to be agreed'}</span>
	</div>
</div>
<StageSteps stage={project.stage} client />
{#if project.plan_update === 'not_sent'}
	<p class="studio-note" data-testid="plan-update">The studio is updating the plan. You'll be asked to confirm the changes here.</p>
{/if}
<p class="muted" data-testid="rounds-used">
	{project.round_limit === 0
		? `Rounds used ${project.rounds_used} · every feedback round needs the studio's OK`
		: `Rounds used ${project.rounds_used} of ${project.round_limit}`}{project.extra_rounds > 0 ? ` (+${project.extra_rounds} extra)` : ''}
</p>
<nav class="media-links" aria-label="Project files">
	{#if can.includes('version.view_shared')}
		<a href="/projects/{id}/versions/latest" data-testid="latest-version-link">Latest version</a>
		<a href="/projects/{id}/versions" data-testid="versions-link">All versions</a>
	{/if}
	<a href="/projects/{id}/brief">Brief and references</a>
	<a href="/projects/{id}/delivery">Final delivery</a>
</nav>

{#if project.studio_note}
	<p class="studio-note" data-testid="studio-note">
		<strong>From the studio:</strong> {project.studio_note.body}
		<span class="muted">· {formatInstant(project.studio_note.posted_at)}</span>
	</p>
{/if}

<section class="action card" class:needs={needsYou} aria-label="Your action">
	<h2>{!needsYou ? 'Nothing is waiting for you' : canActOnSomething ? 'Your action' : 'Waiting for your client lead'}</h2>

	{#if awaitingPlan}
		<div class="item" data-testid="action-plan">
			<h3>{project.plan_update === 'waiting_for_client' ? 'Please confirm the updated plan' : 'Please confirm the plan'}</h3>
			<p class="muted">These are the dates we are agreeing with you. Once you confirm, they are fixed; moving one later needs your approval.</p>
			<ul class="dates">
				{#each planDates as m (m.position)}
					<li><span>{m.name}</span> <strong>{formatDay(m.due_date)}</strong></li>
				{/each}
			</ul>
			{#if canConfirm}
				<button type="button" class="btn big" disabled={!ready} aria-disabled={waiting} onclick={confirmPlan}>{working === 'confirm' ? 'Confirming…' : 'Confirm plan'}</button>
			{:else}
				<p class="muted">A client lead confirms the plan here, or tells the studio, who records it for you.</p>
			{/if}
		</div>
	{/if}

	{#each pending as c (c.id)}
		<div class="item" data-testid="action-date-change">
			<h3>{heading(c)}</h3>
			{#if c.kind === 'move'}
				<p>
					<strong>{c.milestone_name}</strong>: {formatDay(c.from_date)} → <strong>{formatDay(c.to_date)}</strong>
				</p>
			{:else}
				<p>
					<strong>{c.milestone_name}</strong> is agreed for {formatDay(c.from_date)}.
					{c.kind === 'remove'
						? 'If you approve, it comes off the plan.'
						: 'If you approve, it becomes studio work without a date agreed with you.'}
					Nothing changes unless you approve.
				</p>
			{/if}
			<p class="muted">“{c.reason}”</p>
			{#if canDecide}
				<label>Add a note (optional)
					<input class="field" type="text" maxlength="500" value={notes[c.id] ?? ''} oninput={(e) => (notes[c.id] = e.currentTarget.value)} />
				</label>
				{#if awaitingPlan}
					<!-- Approving waits for the plan (the API refuses it: plan_sent); declining does not. -->
					<p class="muted" data-testid="decide-wait">
						{canConfirm
							? 'Confirm the plan above first; then you can approve this request.'
							: 'The plan above needs confirming first; then this request can be approved.'}
					</p>
				{/if}
				<div class="buttons">
					{#if !awaitingPlan}
						<button type="button" class="btn big" disabled={!ready} aria-disabled={waiting} onclick={() => decide(c, true)}>
							{c.kind === 'remove' ? 'Approve removal' : c.kind === 'make_internal' ? 'Approve change' : 'Approve new date'}
						</button>
					{/if}
					<button type="button" class="btn big secondary" disabled={!ready} aria-disabled={waiting} onclick={() => decide(c, false)}>Decline</button>
				</div>
			{:else}
				<p class="muted">A client lead decides this here, or tells the studio, who records it for you.</p>
			{/if}
		</div>
	{/each}

	{#each reviewActions as a (a.key)}
		<div class="item" data-testid="action-review">
			<p>{a.text}</p>
			{#if a.href}<a class="btn big" href={a.href}>{a.action}</a>{/if}
		</div>
	{/each}

	{#if !needsYou}
		<p class="muted">We'll let you know here when the studio needs something from you.</p>
	{/if}
	<FormMessage {message} />
</section>

{#if review}
	<ReviewSummary projectId={id} audience="client" {can} archived={project.archived} {review} />
{/if}

<section aria-label="Progress">
	<h2>Where things stand</h2>
	{#if recorded}
		<div class="studio-note recorded" data-testid="plan-confirmed">
			<p>Confirmed by the studio on your behalf · agreed {viaPhrase(recorded.via)}, {dayText(recorded.agreed_on)}</p>
			<p class="muted note">“{recorded.note}”</p>
		</div>
	{/if}
	{#if milestones.length === 0}
		<p class="muted">The studio is still planning this project.</p>
	{:else}
		<ol class="line">
			{#each milestones as m (m.id)}
				<li class:now={m.id === currentId} aria-current={m.id === currentId ? 'step' : undefined}>
					<span class="dot status-{m.status}" aria-hidden="true"></span>
					<div>
						<strong>{m.name}</strong>
						<span class="muted">{STATUS_LABEL[m.status]}{m.id === currentId ? ' · now' : ''}</span>
						{#if m.due_date}
							<span class="due">{m.agreed ? '◆ Agreed ' : 'Planned '}{formatDay(m.due_date)}</span>
						{/if}
					</div>
				</li>
			{/each}
		</ol>
	{/if}
</section>

{#if projectPeople}
	<ProjectPeople projectId={id} people={projectPeople} studio={false} />
{/if}

<section aria-labelledby="history-title">
	<h2 id="history-title">History</h2>
	<History entries={history} audience="client" {traces} />
</section>

<style>
	.media-links {
		display: flex;
		flex-wrap: wrap;
		gap: 0 var(--space-5);
	}
	.media-links a {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
		color: var(--accent);
		font-weight: 600;
	}
	.back {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
	}
	.head {
		display: flex;
		flex-wrap: wrap;
		justify-content: space-between;
		align-items: center;
		gap: var(--space-3);
	}
	.badges {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-4);
		align-items: center;
	}
	section {
		margin-top: var(--space-5);
	}
	.studio-note {
		border-left: 3px solid var(--accent);
		padding-left: var(--space-4);
	}
	.action.needs {
		border-color: var(--accent);
	}
	.action.needs h2 {
		color: var(--accent);
	}
	.item + .item {
		margin-top: var(--space-5);
		padding-top: var(--space-4);
		border-top: 1px solid var(--border);
	}
	h3 {
		font-size: 1.05rem;
	}
	.dates {
		list-style: none;
		padding: 0;
		margin: var(--space-3) 0;
		display: grid;
		gap: var(--space-2);
	}
	.dates li {
		display: flex;
		justify-content: space-between;
		gap: var(--space-4);
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-5) var(--space-4);
		margin-top: var(--space-3);
	}
	.big {
		min-height: 52px;
		min-width: 12rem;
	}
	label {
		display: grid;
		gap: var(--space-1);
		font-size: 0.85rem;
		color: var(--text-2);
	}
	.line {
		list-style: none;
		padding: 0;
		margin: 0;
		display: grid;
		gap: var(--space-4);
	}
	.line li {
		display: flex;
		gap: var(--space-3);
		align-items: flex-start;
	}
	.line li > div {
		display: grid;
	}
	.dot {
		margin-top: 5px;
		width: 14px;
		height: 14px;
		border-radius: 50%;
		border: 2px solid var(--text-2);
		flex: none;
	}
	.dot.status-done {
		background: var(--success);
		border-color: var(--success);
	}
	.dot.status-in_progress {
		border-color: var(--accent);
		background: var(--accent);
	}
	.now strong {
		color: var(--accent);
	}
	.due {
		color: var(--client);
		font-size: 0.9rem;
	}
	.recorded {
		display: grid;
		gap: var(--space-1);
		margin-bottom: var(--space-4);
	}
	.recorded p {
		margin: 0;
	}
	.note {
		white-space: pre-line;
		overflow-wrap: anywhere;
	}
</style>
