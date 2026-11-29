<script lang="ts">
	import { onMount } from 'svelte';
	import { invalidateAll } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import { errorText } from '$lib/admin/errors';
	import HealthBadge from '$lib/components/HealthBadge.svelte';
	import StageSteps from '$lib/components/StageSteps.svelte';
	import { KIND_LABEL, STATUS_LABEL, formatDay, formatInstant } from '$lib/format';
	import type { ClientMilestone, ClientPlan, ClientProject, DateChange } from './types';

	let {
		id,
		project,
		milestones,
		plan,
		dateChanges,
		can
	}: {
		id: string;
		project: ClientProject;
		milestones: ClientMilestone[];
		plan: ClientPlan;
		dateChanges: DateChange[];
		can: string[];
	} = $props();

	let ready = $state(false);
	onMount(() => (ready = true));
	let busy = $state(false);
	let message = $state('');
	let notice = $state('');
	let notes = $state<Record<string, string>>({});

	const awaitingPlan = $derived(plan.plan_status === 'sent' && !!plan.snapshot);
	const pending = $derived(dateChanges.filter((c) => c.status === 'pending'));
	const decided = $derived(dateChanges.filter((c) => c.status !== 'pending'));
	const needsYou = $derived(awaitingPlan || pending.length > 0);
	const canConfirm = $derived(can.includes('plan.confirm'));
	const canDecide = $derived(can.includes('date_change.decide'));
	const planDates = $derived((plan.snapshot?.milestones ?? []).filter((m) => m.kind !== 'internal'));
	// "Now": the first milestone that is not finished.
	const currentId = $derived(milestones.find((m) => m.status !== 'done')?.id);

	async function act(fn: () => Promise<Response>, done: string) {
		if (busy) return;
		busy = true;
		message = '';
		notice = '';
		const res = await fn();
		busy = false;
		if (res.ok) {
			notice = done;
			await invalidateAll();
		} else {
			message = await errorText(res);
			await invalidateAll();
		}
	}

	const confirmPlan = () =>
		act(
			() => sendJson(fetch, 'POST', `/api/projects/${id}/plan/confirm`, { version: plan.snapshot?.version }),
			'Thank you. The plan is confirmed and the dates are agreed.'
		);

	const decide = (change: DateChange, approve: boolean) =>
		act(
			() =>
				sendJson(fetch, 'POST', `/api/date-changes/${change.id}/decide`, {
					approve,
					note: notes[change.id]?.trim() || undefined
				}),
			approve ? 'Thank you. The new date is agreed.' : 'Thank you. The original date stays.'
		);

	const STATUS_WORD: Record<string, string> = {
		approved: 'New date agreed',
		declined: 'Kept the original date',
		withdrawn: 'Withdrawn by the studio'
	};
</script>

<p><a href="/">← All projects</a></p>
<header class="head">
	<h1>{project.name}</h1>
	<div class="badges">
		<HealthBadge health={project.health} />
		<span>{project.delivery_date ? `Delivery ${formatDay(project.delivery_date)}` : 'Delivery date to be agreed'}</span>
	</div>
</header>
<StageSteps stage={project.stage} />
<p class="muted">Review rounds used: {project.rounds_used} of {project.round_limit}</p>

{#if project.studio_note}
	<p class="studio-note" data-testid="studio-note">
		<strong>From the studio:</strong> {project.studio_note.body}
		<span class="muted">· {formatInstant(project.studio_note.posted_at)}</span>
	</p>
{/if}

<section class="action card" class:needs={needsYou} aria-label="Your action">
	<h2>{needsYou ? 'Your action' : 'Nothing is waiting for you'}</h2>

	{#if awaitingPlan}
		<div class="item" data-testid="action-plan">
			<h3>Please confirm the plan</h3>
			<p class="muted">These are the dates we are agreeing with you. Once you confirm, they are fixed; moving one later needs your approval.</p>
			<ul class="dates">
				{#each planDates as m (m.position)}
					<li><span>{m.name}</span> <strong>{formatDay(m.due_date)}</strong></li>
				{/each}
			</ul>
			{#if canConfirm}
				<button type="button" class="btn big" disabled={!ready || busy} onclick={confirmPlan}>Confirm plan</button>
			{:else}
				<p class="muted">A client lead on this project needs to confirm the plan.</p>
			{/if}
		</div>
	{/if}

	{#each pending as c (c.id)}
		<div class="item" data-testid="action-date-change">
			<h3>The studio asks to move a date</h3>
			<p>
				<strong>{c.milestone_name}</strong>: {formatDay(c.from_date)} → <strong>{formatDay(c.to_date)}</strong>
			</p>
			<p class="muted">“{c.reason}”</p>
			{#if canDecide}
				<label>Add a note (optional)
					<input class="field" type="text" value={notes[c.id] ?? ''} oninput={(e) => (notes[c.id] = e.currentTarget.value)} />
				</label>
				<div class="buttons">
					<button type="button" class="btn big" disabled={!ready || busy} onclick={() => decide(c, true)}>Approve new date</button>
					<button type="button" class="btn big secondary" disabled={!ready || busy} onclick={() => decide(c, false)}>Decline</button>
				</div>
			{:else}
				<p class="muted">A client lead on this project decides this.</p>
			{/if}
		</div>
	{/each}

	{#if !needsYou}
		<p class="muted">We'll let you know here when the studio needs something from you.</p>
	{/if}
	{#if message}<p class="error-text" role="alert">{message}</p>{/if}
	{#if notice}<p role="status">{notice}</p>{/if}
</section>

<section aria-label="Progress">
	<h2>Where things stand</h2>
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

{#if decided.length > 0}
	<section aria-label="Date changes">
		<h2>Date changes</h2>
		<ul class="plain">
			{#each decided as c (c.id)}
				<li>
					<strong>{c.milestone_name}</strong>: {formatDay(c.from_date)} → {formatDay(c.to_date)}
					<span class="muted">· {STATUS_WORD[c.status]}</span>
				</li>
			{/each}
		</ul>
	</section>
{/if}

<style>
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
		gap: var(--space-3);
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
	.plain {
		list-style: none;
		padding: 0;
		margin: 0;
		display: grid;
		gap: var(--space-2);
	}
</style>
