<script lang="ts">
	/**
	 * "Your turn": the one filled card of the client's project page. The first thing in full with
	 * the page's orange button, the rest below it as lines, then what a colleague is doing. The
	 * list, its order and who can act come from the server.
	 */
	import { invalidateAll } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import { rowDay } from '$lib/format';
	import type { ClientProgress, NeedItem } from '$lib/home/types';
	import type { ClientMilestone, ClientPlan, DateChange } from '$lib/project/types';
	import DayBar from '$lib/ui/DayBar.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator, type MutateResult } from '$lib/ui/mutate.svelte';
	import DateAnswer from './DateAnswer.svelte';
	import PlanAnswer from './PlanAnswer.svelte';
	import type { PlanQuestion, ReviewStateClient } from './types';
	import { NO_RUSH, answerDay, askWhom, cannotFinish, extraAsked, extraWaits, reviewDue, turnSentence, unsentLine, versionName, waitingLine } from './words';

	let { id, userId, progress, plan, milestones, dateChanges, questions, review, main, readOnly = false, rounds = '' }: {
		id: string;
		userId: string;
		progress: ClientProgress;
		plan: ClientPlan;
		milestones: ClientMilestone[];
		dateChanges: DateChange[];
		questions: PlanQuestion[];
		review: ReviewStateClient | null;
		/** The orange button may be in this card. */
		main: boolean;
		readOnly?: boolean;
		/** "Feedback rounds: 0 of 3 used": said next to the Review button, where it is a limit to watch. */
		rounds?: string;
	} = $props();

	let ready = $state(false);
	$effect(() => {
		ready = true;
	});
	const m = useMutator();
	let working = $state('');
	let message = $state('');
	let attempt = $state(0);
	/** The item the message is about: it stands right under that item's buttons. */
	let about = $state('');
	let said = $state('');
	let heading: HTMLElement | undefined = $state();

	const today = $derived(progress.today);
	const changeOf = (n: NeedItem) => dateChanges.find((c) => c.id === n.subject_id);
	const planNeed = $derived(progress.needs_you.find((n) => n.kind === 'confirm_plan' && n.can_finish));
	/** Date questions that go into the plan's card. */
	const folded = $derived(
		planNeed
			? progress.needs_you
					.filter((n) => n.kind === 'decide_date_change' && n.can_finish)
					.flatMap((need) => {
						const change = changeOf(need);
						return change ? [{ need, change }] : [];
					})
			: []
	);
	/** The requests of one ask (0127: the studio is late on several agreed dates), earliest first. */
	const groupOf = (c: DateChange | undefined): DateChange[] =>
		c?.group_id
			? dateChanges.filter((x) => x.group_id === c.group_id && x.status === 'pending').sort((a, b) => a.from_date.localeCompare(b.from_date))
			: [];
	/** One ask is answered as one: only its first request stands in the list. */
	const grouped = (n: NeedItem) => {
		const g = n.kind === 'decide_date_change' ? groupOf(changeOf(n)) : [];
		return g.length > 1 && g[0].id !== n.subject_id;
	};
	const items = $derived(
		progress.needs_you.filter((n) => n.can_act && !folded.some((f) => f.need.key === n.key) && !grouped(n))
	);
	const placed = $derived(items.some((n) => n.key === about));
	const waits = $derived(progress.needs_you.filter((n) => !n.can_act));
	const rows = $derived((plan.snapshot?.milestones ?? []).filter((x) => x.kind !== 'internal'));
	const newNames = $derived(
		planNeed?.plan_update
			? rows.filter((r) => !milestones.some((x) => x.name === r.name && x.agreed)).map((r) => r.name)
			: []
	);
	/** A review the studio opened again: the client is told why they are asked a second time. */
	const reopened = (n: NeedItem) => review?.milestones.find((x) => x.reopened && x.current_version === n.version_id);
	const contactName = $derived(askWhom(progress.contact));
	const asked = $derived(extraWaits(progress, review));

	const DECIDE: Record<string, string> = {
		already_confirmed: 'These dates were confirmed a moment ago. The page now shows it.',
		request_stale: 'That date has changed since the studio asked. The studio can send you a new question.',
		already_decided: 'This was answered a moment ago. The page now shows how.',
		// CLIENT-4: the studio took the request back before it was decided.
		request_withdrawn: 'The studio took this question back, so there is nothing to answer. The page now shows what is current.',
		// CLIENT-5: the person lost the right to decide (a new role, or taken off the project).
		not_found: 'You can no longer answer this. Ask a colleague who can, or the studio.',
		not_sent: 'The studio has taken the plan back to change it. You get the new one here.',
		plan_changed: 'The studio changed the plan. Look at the dates again.',
		plan_sent: 'Confirm the dates first, then you can say yes to this.',
		dates_out_of_order:
			'The plan has changed since: this date would now be out of order with the others. Say no, or ask the studio.'
	};

	/** A refusal, or "nothing arrived" in the words of this button. */
	async function refused(result: MutateResult, lost: string) {
		attempt += 1;
		message = result.status === 'error' && !result.res ? `${lost} Check your connection and try again.` : messageOf(result, { confirmed: true });
		if (result.status === 'error' && result.code === 'already_confirmed') await invalidateAll();
	}

	async function confirmPlan(answers: { id: string; approve: boolean }[]) {
		if (m.busy) return;
		message = '';
		said = '';
		working = 'plan';
		about = planNeed?.key ?? '';
		const version = planNeed?.plan_version ?? plan.snapshot?.version;
		const name = (cid: string) => dateChanges.find((c) => c.id === cid)?.milestone_name ?? 'the new date';
		const confirmed = await m.run(() => sendJson(fetch, 'POST', `/api/projects/${id}/plan/confirm`, { version }), {
			messages: DECIDE,
			invalidate: answers.length === 0,
			fallback: () => heading
		});
		if (confirmed.status !== 'ok') {
			working = '';
			return refused(confirmed, 'Not confirmed.');
		}
		// The plan first: the server takes a yes to a new date only for confirmed dates. An answer
		// that does not arrive leaves its question on the page, and the sentence says which one.
		for (const [i, a] of answers.entries()) {
			const r = await m.run(() => sendJson(fetch, 'POST', `/api/date-changes/${a.id}/decide`, { approve: a.approve }), {
				messages: DECIDE,
				invalidate: i === answers.length - 1,
				fallback: () => heading
			});
			if (r.status !== 'ok') {
				working = '';
				const left = name(a.id);
				await invalidateAll().catch(() => {});
				attempt += 1;
				message = `The dates are confirmed. Your answer about ${left} was not saved: ${messageOf(r, { confirmed: true })}`;
				return;
			}
		}
		working = '';
		said = 'The dates are confirmed.';
	}

	async function decide(change: DateChange, approve: boolean, note: string) {
		if (m.busy) return;
		// Taking a step away cannot be undone here, so it still asks; another date is one tap.
		if (approve && change.kind !== 'move') {
			const ok = await confirmAction({
				title: change.kind === 'remove' ? `Take ${change.milestone_name} off the plan?` : `Make ${change.milestone_name} a studio step?`,
				body: `The date agreed for it (${rowDay(change.from_date, today)}) goes. The studio then sends you the new plan to confirm.`,
				confirmLabel: change.kind === 'remove' ? 'Take it off' : 'Change it'
			});
			if (!ok) return;
		}
		message = '';
		said = '';
		working = change.id;
		about = items.find((n) => n.subject_id === change.id)?.key ?? '';
		const r = await m.run(
			() => sendJson(fetch, 'POST', `/api/date-changes/${change.id}/decide`, { approve, note: note || undefined }),
			{ messages: DECIDE, fallback: () => heading }
		);
		working = '';
		if (r.status !== 'ok') return refused(r, 'Your answer was not saved.');
		said =
			approve && change.to_date
				? `${change.milestone_name} moves to ${rowDay(change.to_date, today)}.`
				: approve
					? 'The studio sends you the new plan.'
					: `${change.milestone_name} stays on ${rowDay(change.from_date, today)}.`;
	}

	async function decideGroup(changes: DateChange[], approve: boolean) {
		if (m.busy || !changes[0]?.group_id) return;
		message = '';
		said = '';
		working = changes[0].id;
		about = items.find((n) => n.subject_id === changes[0].id)?.key ?? '';
		const r = await m.run(
			() => sendJson(fetch, 'POST', `/api/date-changes/groups/${changes[0].group_id}/decide`, { approve }),
			{ messages: DECIDE, fallback: () => heading }
		);
		working = '';
		if (r.status !== 'ok') return refused(r, 'Your answer was not saved.');
		said = approve ? 'The new dates are agreed.' : 'The dates stay as they were.';
	}

	async function question(text: string): Promise<boolean> {
		message = '';
		working = 'question';
		about = planNeed?.key ?? '';
		const r = await m.run(() => sendJson(fetch, 'POST', `/api/projects/${id}/plan/question`, { text }), {
			messages: { not_sent: DECIDE.not_sent, not_found: DECIDE.not_found }
		});
		working = '';
		if (r.status !== 'ok') {
			await refused(r, 'Not sent. Your text is kept.');
			return false;
		}
		said = `Sent to ${contactName}.`;
		return true;
	}
</script>

{#snippet again(n: NeedItem)}
	{@const r = n.kind === 'review' ? reopened(n) : undefined}
	{#if r}
		<p data-testid="reopened">The studio opened this review again, so your team can comment again{r.reopen_reason ? `: “${r.reopen_reason}”` : '.'}</p>
	{/if}
{/snippet}

<p class="sr-only" role="status">{said}</p>
<section id="needs-you" class:card={items.length > 0} aria-label="Your turn" data-testid="turn-card">
	{#each items as n, i (n.key)}
		{@const c = n.kind === 'decide_date_change' ? changeOf(n) : undefined}
		<div
			class="item"
			id={n.kind === 'confirm_plan' ? 'plan' : c ? `change-${c.id}` : undefined}
			data-testid={n.kind === 'confirm_plan' ? 'action-plan' : n.kind === 'review' ? 'action-review' : 'action-date-change'}
			data-key={n.key}
		>
			{#if i === 0}<h2 tabindex="-1" bind:this={heading}>{turnSentence(n, today)}</h2>
			{:else}<h3>{turnSentence(n, today).replace('Your turn: ', 'Then: ')}</h3>{/if}
			{#if n.urgency}<div class="bar"><DayBar urgency={n.urgency} {today} due={answerDay(n.due_on, today)} /></div>{/if}
			{#if n.on_hold && n.kind !== 'review'}<p data-testid="no-rush">{NO_RUSH}</p>{/if}
			{#if n.kind === 'confirm_plan'}
				{#if n.can_finish}
					<PlanAnswer
						{id}
						{userId}
						{rows}
						{newNames}
						asks={folded}
						{questions}
						{contactName}
						{today}
						due={n.due_on}
						ready={ready && !readOnly}
						busy={m.busy}
						confirming={working === 'plan'}
						main={main && i === 0}
						onconfirm={confirmPlan}
						onquestion={question}
					/>
				{/if}
			{:else if c && groupOf(c).length > 1}
				{@const g = groupOf(c)}
				<div class="group" data-testid="date-change-group">
					<p>{g[0].reason}</p>
					<ul>
						{#each g as x (x.id)}
							<li>{x.milestone_name}: {x.to_date ? rowDay(x.to_date, today) : ''} <span class="was">(now {rowDay(x.from_date, today)})</span></li>
						{/each}
					</ul>
					<div class="answers">
						<button type="button" class="btn" disabled={!ready || readOnly} aria-disabled={m.busy} onclick={() => decideGroup(g, true)}>Approve the new dates</button>
						<button type="button" class="btn" disabled={!ready || readOnly} aria-disabled={m.busy} onclick={() => decideGroup(g, false)}>Keep the dates</button>
					</div>
				</div>
			{:else if c}
				<DateAnswer
					change={c}
					need={n}
					{today}
					ready={ready && !readOnly}
					busy={m.busy}
					blocked={n.blocked_by_plan}
					onanswer={(yes, note) => decide(c, yes, note)}
				/>
			{:else if n.kind === 'review'}
				<div class="review">
					<div>
						{@render again(n)}
						{#if reviewDue(n, today)}<p>{reviewDue(n, today)}</p>{/if}
						{#if unsentLine(n)}<p class="unsent" data-testid="action-drafts">{unsentLine(n)}</p>{/if}
						{#if rounds}<p class="rounds" data-testid="rounds-near-review">{rounds}</p>{/if}
						{#if !n.can_finish}<p data-testid="cannot-finish">{cannotFinish(n, progress.contact)}</p>{/if}
					</div>
					{#if n.can_open}
						<a class="btn" class:quiet={!(main && i === 0)} href={n.href} aria-label="Review {versionName(n)}">Review</a>
					{/if}
				</div>
			{/if}
			{#if n.key === about}<FormMessage {message} {attempt} />{/if}
		</div>
	{:else}
		<h2 class="nothing" tabindex="-1" bind:this={heading}>Nothing for you right now</h2>
		{#if asked}<p data-testid="extra-asked">{extraAsked(contactName)}.</p>{/if}
	{/each}
	{#if !placed}<FormMessage {message} {attempt} />{/if}
</section>

{#if waits.length > 0}
	<!-- The plan's dates stay readable for a colleague who cannot confirm them. -->
	<section id="waiting-for-lead" aria-label="With your team">
		{#each waits as n (n.key)}
			<div
				class="wait"
				id={n.kind === 'confirm_plan' ? 'plan' : n.kind === 'decide_date_change' ? `change-${n.subject_id}` : undefined}
				data-testid={n.kind === 'confirm_plan' ? 'action-plan' : n.kind === 'review' ? 'action-review' : 'action-date-change'}
				data-key={n.key}
			>
				<p data-testid="cannot-finish">{waitingLine(n, today, progress.contact)}</p>
				{@render again(n)}
				{#if n.kind === 'review' && n.can_open}<a href={n.href}>{versionName(n)}</a>{/if}
			</div>
		{/each}
	</section>
{/if}

<style>
	section {
		margin: 0 0 var(--space-5);
		scroll-margin-top: calc(var(--top) + var(--space-4));
	}
	/* Each thing to do is a card of its own: the review is never inside the dates' card. */
	.item {
		scroll-margin-top: calc(var(--top) + var(--space-4));
	}
	.card .item {
		background: var(--surface-1);
		border-radius: var(--radius-card);
		padding: var(--space-5);
	}
	.bar {
		margin: var(--space-2) 0 var(--space-3);
	}
	.group ul {
		margin: 0 0 var(--space-3);
		padding-left: var(--space-5);
	}
	.group .was {
		color: var(--text-2);
	}
	.group .answers {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.item + .item {
		margin-top: var(--space-3);
	}
	/* "2 comments not sent yet" is something to act on: it stands out. */
	.unsent {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.rounds {
		color: var(--text);
	}
	h2,
	h3 {
		margin: 0 0 var(--space-1);
	}
	h3 {
		font: var(--t-strong);
	}
	h2:focus:not(:focus-visible) {
		outline: none;
	}
	.nothing {
		margin: 0;
	}
	p {
		margin: 0;
	}
	.review {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3) var(--space-5);
	}
	.wait {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0 var(--space-3);
		min-height: 32px;
		scroll-margin-top: calc(var(--top) + var(--space-4));
	}
	.wait a {
		display: inline-flex;
		align-items: center;
		min-height: var(--hit);
	}
	@media (max-width: 767px) {
		.card .item {
			padding: var(--space-4);
		}
		.review > .btn {
			width: 100%;
		}
	}
</style>
