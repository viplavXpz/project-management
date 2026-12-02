<script lang="ts">
	import { onMount } from 'svelte';
	import { invalidate } from '$app/navigation';
	import { page } from '$app/state';
	import { sendJson } from '$lib/api/client';
	import HealthBadge from '$lib/components/HealthBadge.svelte';
	import StageSteps from '$lib/components/StageSteps.svelte';
	import { STATUS_LABEL, formatDay, formatInstant, istToday } from '$lib/format';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import History from './History.svelte';
	import { dayText, viaPhrase } from './history';
	import ContactCard from './ContactCard.svelte';
	import ProjectPeople from './ProjectPeople.svelte';
	import ReviewSummary from './ReviewSummary.svelte';
	import WhereThingsStand from './WhereThingsStand.svelte';
	import {
		cannotFinishLine,
		draftsLine,
		needButton,
		needHref,
		needLine,
		needsHeading,
		waitingHeading
	} from '$lib/home/needs';
	import type { ClientProgress, NeedItem } from '$lib/home/types';
	import { roundsUsedLine } from '$lib/review/round-lines';
	import type {
		ClientMilestone,
		ClientPlan,
		ClientProject,
		DateChange,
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
		progress,
		can
	}: {
		id: string;
		project: ClientProject;
		milestones: ClientMilestone[];
		plan: ClientPlan;
		dateChanges: DateChange[];
		projectPeople: PeopleClient | null;
		/** What waits on the client and where things stand, from the server (`GET …/progress`, Plan 6 D7, D11-D14). */
		progress: ClientProgress;
		can: string[];
	} = $props();

	let ready = $state(false);
	onMount(() => {
		ready = true;
		// Plan 6 D18: until live updates (Plan 7), coming back to the window reloads what waits.
		const refresh = () => {
			if (document.visibilityState === 'visible') invalidate('app:client-progress');
		};
		document.addEventListener('visibilitychange', refresh);
		return () => document.removeEventListener('visibilitychange', refresh);
	});
	const mutator = useMutator();
	const busy = $derived(mutator.busy);
	const waiting = $derived(busy ? 'true' : undefined);
	let message = $state('');
	let notes = $state<Record<string, string>>({});

	// "Your action" is the server's list, in its order (D7): nothing here decides what waits.
	const needs = $derived(progress.needs_you);
	// What the person can act on, and (QA-2) what only a client lead can: under a heading of its own.
	const actItems = $derived(needs.filter((n) => n.can_act));
	const waitItems = $derived(needs.filter((n) => !n.can_act));
	const needsYou = $derived(actItems.length > 0);
	const today = $derived(progress.today);
	/** The request a date-change item is about (its details, reason and note field). */
	function requestOf(n: NeedItem): DateChange | undefined {
		return dateChanges.find((c) => c.id === n.subject_id);
	}
	let working = $state('');
	// A plan the studio confirmed for the client: how and when they agreed, and the note (verbatim).
	const recorded = $derived(plan.plan_status === 'confirmed' ? (plan.snapshot?.on_behalf ?? null) : null);
	const planDates = $derived((plan.snapshot?.milestones ?? []).filter((m) => m.kind !== 'internal'));
	// "Now": the server's current step (Plan 6 D16: the first milestone not done, computed once);
	// the steps are the milestones in plan order.
	const currentIndex = $derived(progress.steps.findIndex((s) => s.current));

	/** Run a decision; a refusal (already decided, plan changed…) reloads so the page shows now. */
	async function act(fn: () => Promise<Response>, done: string) {
		message = '';
		const result = await mutator.run(fn, { done, messages: DECIDE_MESSAGES });
		working = '';
		// Every decision here was confirmed in a dialog first.
		message = messageOf(result, { confirmed: true });
	}

	async function confirmPlan(version: number | null | undefined) {
		if (busy) return;
		const ok = await confirmAction({
			title: 'Confirm the plan?',
			body: 'These dates become agreed. After this, the studio needs your approval to move any of them later.',
			confirmLabel: 'Confirm plan'
		});
		if (!ok) return;
		working = 'confirm';
		await act(
			() => sendJson(fetch, 'POST', `/api/projects/${id}/plan/confirm`, { version: version ?? plan.snapshot?.version }),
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

	/** The newest entries only; the rest is on the history page (D14). */
	const recent = $derived(progress.recent_history);
	const oldestRecentDay = $derived(recent.length ? recent[recent.length - 1].happened_on : '');
	/**
	 * What the studio withdrew leaves a line in the history (P-11), when the API lists it. With
	 * older entries behind "See all history", a line older than the newest five stays out too.
	 */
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
			.filter((t) => !progress.history_more || t.day >= oldestRecentDay)
	);

	/** Wording for refusals the default sentences phrase for the studio (P-9). */
	const DECIDE_MESSAGES: Record<string, string> = {
		already_confirmed: 'This plan has already been confirmed. Reload the page to see it.',
		request_stale: 'The date this request asked about has changed since. The studio can send you a new request.',
		already_decided: 'This request has already been decided. The page now shows how.',
		// CLIENT-4: the studio took the request back before it was decided.
		request_withdrawn: 'The studio withdrew this request, so there is nothing to decide. The page now shows what is current.',
		// CLIENT-5: the person lost the right to decide (demoted, or removed from the project).
		not_found:
			'You can no longer confirm or decide this. Ask a client lead on your team, or the studio. The page now shows what you can do.',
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

{#if Object.keys(page.data.me?.project_caps ?? {}).length > 1}
	<p><a class="back" href="/">← All projects</a></p>
{/if}
<div class="head">
	<h1>{project.name}</h1>
	<div class="badges">
		<HealthBadge health={project.health} />
		<span>{project.delivery_date ? `Delivery ${formatDay(project.delivery_date)}` : 'Delivery date to be agreed'}</span>
	</div>
</div>
<ContactCard contact={progress.contact} projectName={project.name} />
<StageSteps stage={project.stage} client />
{#if project.plan_update === 'not_sent'}
	<p class="studio-note" data-testid="plan-update">The studio is updating the plan. You'll be asked to confirm the changes here.</p>
{/if}
<p class="muted" data-testid="rounds-used">
	{roundsUsedLine(project)}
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
	<p class="studio-note" id="studio-note" data-testid="studio-note">
		<strong>From the studio:</strong> {project.studio_note.body}
		<span class="muted">· {formatInstant(project.studio_note.posted_at)}</span>
	</p>
{/if}

{#snippet needItem(n: NeedItem)}
		{#if n.kind === 'confirm_plan'}
			<div class="item" id="plan" data-testid="action-plan" data-key={n.key}>
				<h3>{needLine(n, today)}</h3>
				<p class="muted">These are the dates we are agreeing with you. Once you confirm, they are fixed; moving one later needs your approval.</p>
				<ul class="dates">
					{#each planDates as m (m.position)}
						<li><span>{m.name}</span> <strong>{formatDay(m.due_date)}</strong></li>
					{/each}
				</ul>
				{#if n.can_finish}
					<button type="button" class="btn big" disabled={!ready} aria-disabled={waiting} onclick={() => confirmPlan(n.plan_version)}>{working === 'confirm' ? 'Confirming…' : 'Confirm plan'}</button>
				{:else}
					<p class="muted" data-testid="cannot-finish">{cannotFinishLine(n)}</p>
				{/if}
			</div>
		{:else if n.kind === 'decide_date_change'}
			{@const c = requestOf(n)}
			<div class="item" id="change-{n.subject_id}" data-testid="action-date-change" data-key={n.key}>
				<h3>{c ? heading(c) : needLine(n, today)}</h3>
				{#if c}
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
				{/if}
				{#if n.can_finish && c}
					<label>Add a note (optional)
						<input class="input" type="text" maxlength="500" value={notes[c.id] ?? ''} oninput={(e) => (notes[c.id] = e.currentTarget.value)} />
					</label>
					{#if n.blocked_by_plan}
						<!-- Approving waits for the plan (the API refuses it: plan_sent); declining does not. -->
						<p class="muted" data-testid="decide-wait">
							{needs.some((x) => x.kind === 'confirm_plan' && x.can_finish)
								? 'Confirm the plan above first; then you can approve this request.'
								: 'The plan above needs confirming first; then this request can be approved.'}
						</p>
					{/if}
					<div class="buttons">
						{#if !n.blocked_by_plan}
							<button type="button" class="btn big" disabled={!ready} aria-disabled={waiting} onclick={() => decide(c, true)}>
								{c.kind === 'remove' ? 'Approve removal' : c.kind === 'make_internal' ? 'Approve change' : 'Approve new date'}
							</button>
						{/if}
						<button type="button" class="btn big secondary" disabled={!ready} aria-disabled={waiting} onclick={() => decide(c, false)}>Decline</button>
					</div>
				{:else if !n.can_finish}
					<p class="muted" data-testid="cannot-finish">{cannotFinishLine(n)}</p>
				{/if}
			</div>
		{:else}
			<div class="item" data-testid="action-review" data-key={n.key}>
				<p>{needLine(n, today)}</p>
				{#if draftsLine(n)}
					<p class="muted" data-testid="action-drafts">{draftsLine(n)}</p>
				{/if}
				{#if !n.can_finish}
					<p class="muted" data-testid="cannot-finish">{cannotFinishLine(n)}</p>
				{/if}
				{#if can.includes('version.view_shared') && needHref(n)}
					<a class="btn big" href={needHref(n)}>{needButton(n)}</a>
				{/if}
			</div>
		{/if}
{/snippet}

{#if needsYou || needs.length === 0}
	<section id="needs-you" class="action card" class:needs={needsYou} aria-label="Your action">
		<h2>{needsHeading(actItems)}</h2>
		{#each actItems as n (n.key)}
			{@render needItem(n)}
		{/each}
		{#if !needsYou}
			<p class="muted">We'll let you know here when the studio needs something from you.</p>
		{/if}
		<FormMessage {message} />
	</section>
{/if}

{#if waitItems.length > 0}
	<section id="waiting-for-lead" class="action card" aria-labelledby="waiting-h">
		<h2 id="waiting-h">{waitingHeading(waitItems)}</h2>
		{#each waitItems as n (n.key)}
			{@render needItem(n)}
		{/each}
		{#if !needsYou}
			<FormMessage {message} />
		{/if}
	</section>
{/if}

<ReviewSummary projectId={id} audience="client" {can} archived={project.archived} />

<section aria-labelledby="progress-h">
	<h2 id="progress-h">Where things stand</h2>
	<WhereThingsStand projectId={id} {progress} canOpenVersion={can.includes('version.view_shared')} />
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
			{#each milestones as m, i (m.id)}
				<li class:now={i === currentIndex} aria-current={i === currentIndex ? 'step' : undefined}>
					<span class="dot status-{m.status}" aria-hidden="true"></span>
					<div>
						<strong>{m.name}</strong>
						<span class="muted">{STATUS_LABEL[m.status]}{i === currentIndex ? ' · now' : ''}</span>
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
	<History entries={recent} audience="client" {traces} />
	{#if progress.history_more}
		<p>
			<a class="btn secondary see-all" href="/projects/{id}/history" data-testid="see-all-history">See all history</a>
		</p>
	{/if}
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
		color: var(--text-strong);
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
		border-left: 3px solid var(--text-strong);
		padding-left: var(--space-4);
	}
	.action {
		margin-bottom: var(--space-4);
	}
	.action.needs {
		border-color: var(--text-strong);
	}
	.action.needs h2 {
		color: var(--text-strong);
	}
	/* The hash links of "Needs you" (#needs-you, #plan, #change-{id}) land clear of the header. */
	.action,
	.item {
		scroll-margin-top: 5rem;
	}
	.item + .item {
		margin-top: var(--space-5);
		padding-top: var(--space-4);
		border-top: 1px solid var(--border);
	}
	h3 {
		font-size: 17px;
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
		font-size: 13px;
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
		border-color: var(--text-strong);
		background: var(--text-strong);
	}
	.now strong {
		color: var(--text-strong);
	}
	.due {
		color: var(--client);
		font-size: 13px;
	}
	.see-all {
		min-height: 44px;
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
