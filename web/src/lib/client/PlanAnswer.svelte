<script lang="ts">
	/**
	 * The dates to confirm, in one card with every date question that is open: each step has one
	 * line and one date. Where the studio asks for another one, Yes and No stand in that line with
	 * equal weight; the confirm button then sends the plan and those answers together.
	 * "Ask for other dates" sends the studio a question; the plan stays as it was sent.
	 */
	import { rowDay } from '$lib/format';
	import type { NeedItem } from '$lib/home/types';
	import type { ClientPlan, DateChange } from '$lib/project/types';
	import { keepDraft, readDraft } from '$lib/review/draft-store';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { CHECK } from '$lib/ui/icons';
	import { onMount } from 'svelte';
	import { askSentence, changeQuestion, confirmSummary } from './words';
	import type { PlanQuestion } from './types';

	type Row = NonNullable<ClientPlan['snapshot']>['milestones'][number];
	type Ask = { need: NeedItem; change: DateChange };

	let { id, userId, rows, newNames, asks, questions, contactName, today, due = null, ready, busy, confirming, main, onconfirm, onquestion }: {
		id: string;
		userId: string;
		/** The client's own milestones of the sent plan (never an internal one). */
		rows: Row[];
		/** Steps that were not agreed before (an updated plan). */
		newNames: string[];
		/** Open date questions this person can answer. */
		asks: Ask[];
		questions: PlanQuestion[];
		contactName: string;
		today: string;
		/** The day the answer is wanted by. */
		due?: string | null;
		ready: boolean;
		busy: boolean;
		confirming: boolean;
		/** The orange button may be here. */
		main: boolean;
		onconfirm: (answers: { id: string; approve: boolean }[]) => void;
		onquestion: (text: string) => Promise<boolean>;
	} = $props();

	const uid = $props.id();
	let answers = $state<Record<string, boolean>>({});
	let missing = $state('');
	let attempt = $state(0);
	const askOf = (row: Row) =>
		asks.find((a) => a.change.milestone_name === row.name && a.change.from_date === row.due_date) ??
		asks.find((a) => a.change.milestone_name === row.name);
	const loose = $derived(asks.filter((a) => !rows.some((r) => askOf(r) === a)));

	const summary = $derived(
		confirmSummary(
			asks.map((a) => a.change),
			answers,
			today
		)
	);
	/** Rows with no question: they do not change. New steps are listed apart, as added (11.3). */
	const others = $derived(rows.filter((r) => !askOf(r)));
	const added = $derived(others.filter((r) => newNames.includes(r.name)));
	const kept = $derived(others.filter((r) => !newNames.includes(r.name)));

	function confirm() {
		if (busy) return;
		const open = asks.find((a) => answers[a.change.id] === undefined);
		if (open) {
			missing = `Answer first: ${changeQuestion(open.need, today)}`;
			attempt += 1;
			document.getElementById(`${uid}-${open.change.id}-yes`)?.focus();
			return;
		}
		missing = '';
		onconfirm(asks.map((a) => ({ id: a.change.id, approve: answers[a.change.id] })));
	}

	// "Ask for other dates": the text survives a reload and a sign-in, like a comment does.
	const draftKey = $derived(`plan-${id}`);
	let asking = $state(false);
	let text = $state('');
	let problem = $state('');
	let area: HTMLTextAreaElement | undefined = $state();
	onMount(() => {
		text = readDraft(userId, draftKey);
		if (text) asking = true;
	});
	function openQuestion() {
		asking = true;
		setTimeout(() => area?.focus());
	}
	async function send(e: SubmitEvent) {
		e.preventDefault();
		if (busy) return;
		if (!text.trim()) {
			problem = "Write what doesn't work.";
			area?.focus();
			return;
		}
		problem = '';
		if (await onquestion(text.trim())) {
			text = '';
			keepDraft(userId, draftKey, '');
			asking = false;
		}
	}
</script>

{#snippet question(a: Ask)}
	{@const c = a.change}
	<div class="ask" id="change-{c.id}" data-testid="action-date-change" data-key={a.need.key} role="group" aria-labelledby="{uid}-{c.id}-q">
		<p id="{uid}-{c.id}-q" class="q">{askSentence(c, today)}</p>
		<p class="why">The studio's reason: “{c.reason}”</p>
		<div class="two">
			{#each [true, false] as yes (yes)}
				<!-- A card per answer; the chosen one has a check mark and a strong edge (11.4). -->
				<button
					type="button"
					id="{uid}-{c.id}-{yes ? 'yes' : 'no'}"
					class="btn quiet pick"
					aria-pressed={answers[c.id] === yes}
					disabled={!ready}
					onclick={() => {
						answers[c.id] = yes;
						missing = '';
					}}
					><span class="tick" aria-hidden="true">{#if answers[c.id] === yes}<Icon path={CHECK} size={16} />{/if}</span
					>{c.kind === 'move' ? `${yes ? 'Yes' : 'No'}, ${rowDay(yes ? c.to_date : c.from_date, today)}` : yes ? 'Yes' : 'No, keep it'}</button
				>
			{/each}
		</div>
	</div>
{/snippet}

<!-- The question first, in one sentence; the dates that do not change come after, in a small list. -->
{#each rows as row (row.position)}
	{@const a = askOf(row)}
	{#if a}<div class="lead">{@render question(a)}</div>{/if}
{/each}
{#each loose as a (a.change.id)}
	<div class="lead">{@render question(a)}</div>
{/each}
{#if added.length > 0}
	<h3 class="rest">Added</h3>
	<!-- svelte-ignore a11y_no_redundant_roles -->
	<ul role="list" class="dates" aria-label="Added steps">
		{#each added as row (row.position)}
			<li>
				<div class="line">
					<span class="name">{row.name}<span class="new">New</span></span>
					<strong class="num">{rowDay(row.due_date, today)}</strong>
				</div>
			</li>
		{/each}
	</ul>
{/if}
{#if kept.length > 0}
	{@const changing = asks.length > 0 || added.length > 0}
	<h3 class="rest">{changing ? 'Other dates (no change)' : 'The dates'}</h3>
	<!-- svelte-ignore a11y_no_redundant_roles -->
	<ul role="list" class="dates" aria-label={changing ? 'Other dates, no change' : 'The dates'}>
		{#each kept as row (row.position)}
			<li>
				<div class="line">
					<span class="name">{row.name}</span>
					<strong class="num">{rowDay(row.due_date, today)}</strong>
				</div>
			</li>
		{/each}
	</ul>
{/if}

<div class="go">
	{#if asks.length > 0}
		<p class="locks" data-testid="confirm-locks">
			{#if summary.missing > 0}
				Choose Yes or No for {summary.missing === 1 ? 'the question' : `each of the ${summary.missing} questions`} first.
			{:else}
				{summary.lines.length ? `${summary.lines.join('; ')}. ` : ''}We'll keep to these dates and ask you before changing any.
			{/if}
		</p>
	{/if}
	<!-- While "Ask for other dates" is open, sending that is the main thing (11.4). -->
	<button
		type="button"
		class="btn"
		class:quiet={!main || asking}
		disabled={!ready}
		aria-disabled={busy || summary.missing > 0 ? 'true' : undefined}
		data-testid="confirm-plan"
		onclick={confirm}>{confirming ? 'Confirming' : 'Confirm these dates'}</button
	>
	<FormMessage message={missing} {attempt} />
	{#if asks.length === 0}<p>After this, we keep to these dates and ask you before changing any.</p>{/if}
	<p data-testid="no-answer">
		{due
			? `If we don't hear from you by ${rowDay(due, today)}, the studio plans around it and your delivery date may move.`
			: "If we don't hear from you, the studio plans around it and your delivery date may move."}
	</p>
</div>

{#each questions as q (q.id)}
	<p class="asked" data-testid="plan-question">
		{q.mine ? 'You' : q.asked_by} asked: “{q.text}” {contactName} will answer.
	</p>
{/each}
{#if asking}
	<form class="question" onsubmit={send}>
		<label for="{uid}-t">What doesn't work?</label>
		<textarea
			id="{uid}-t"
			class="input"
			rows="3"
			maxlength="500"
			bind:this={area}
			bind:value={text}
			oninput={() => keepDraft(userId, draftKey, text)}
			aria-describedby={problem ? `${uid}-p` : undefined}
			aria-invalid={problem ? 'true' : undefined}
		></textarea>
		<FormMessage message={problem} id="{uid}-p" />
		<div class="row">
			<button type="submit" class="btn quiet" aria-disabled={busy ? 'true' : undefined}>Send to {contactName}</button>
			<button
				type="button"
				class="btn text"
				onclick={() => {
					asking = false;
					problem = '';
				}}>Cancel</button
			>
		</div>
	</form>
{:else}
	<button type="button" class="btn text other" disabled={!ready} onclick={openQuestion}>Ask for other dates</button>
{/if}

<style>
	p {
		margin: 0;
	}
	.dates {
		list-style: none;
		margin: var(--space-2) 0 var(--space-4);
		padding: 0;
	}
	.dates li {
		padding: var(--space-3) 0;
		border-top: 1px solid var(--border);
	}
	.dates li:last-child {
		border-bottom: 1px solid var(--border);
	}
	.line {
		display: flex;
		justify-content: space-between;
		gap: var(--space-4);
	}
	.name {
		font: var(--t-strong);
		color: var(--text-strong);
		min-width: 0;
		hyphens: manual;
		overflow-wrap: break-word;
	}
	.new {
		margin-left: var(--space-2);
		font: var(--t-label);
		color: var(--client);
	}
	.line strong {
		font: var(--t-body);
		color: var(--text-strong);
		flex: none;
	}
	.ask {
		margin-top: var(--space-1);
		scroll-margin-top: calc(var(--top) + var(--space-4));
	}
	.q {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.why {
		margin-top: var(--space-1);
		color: var(--text);
	}
	.lead {
		margin: var(--space-3) 0;
	}
	.rest {
		margin: var(--space-4) 0 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.locks {
		color: var(--text-strong);
	}
	/* Two answers of one width side by side, each date on one line: wider than its half, a button
	   takes its own width, and the pair stands one under the other when they don't both fit
	   ("Yes, Wed 20 Jan / 2027" broke mid-date: UI audit 24 Dec, no. 27). */
	.two {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin-top: var(--space-2);
		max-width: 560px;
	}
	.two > .pick {
		flex: 1 1 0;
		min-width: max-content;
		white-space: nowrap;
	}
	/* The label is centred in its button; the check mark sits at the left edge, out of the flow, so
	   an empty slot never pushes the text off centre (UI audit 23 Dec, 47). */
	.pick {
		position: relative;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		padding: var(--space-1) calc(var(--space-2) + 20px);
		text-align: center;
	}
	.tick {
		position: absolute;
		left: var(--space-2);
		top: 50%;
		display: inline-flex;
		transform: translateY(-50%);
	}
	/* On a phone the two answers stand one under the other, each date on one line. */
	@media (max-width: 767px) {
		.two:has(.pick) {
			flex-direction: column;
		}
		.two > .pick {
			flex: none;
			min-width: 0;
		}
	}
	/* Chosen: the "on" look of a switch (a strong edge, a lighter fill) and a check mark, so it is
	   not colour alone. Orange stays the main button's alone (system 3.2). */
	.pick[aria-pressed='true'] {
		background: var(--surface-3);
		border-color: var(--text-strong);
		box-shadow: inset 0 0 0 1px var(--text-strong);
		color: var(--text-strong);
	}
	.go {
		display: grid;
		gap: var(--space-2);
		justify-items: start;
	}
	.asked {
		margin-top: var(--space-3);
		padding-top: var(--space-3);
		border-top: 1px solid var(--border);
	}
	.other {
		margin: var(--space-1) 0 0 calc(-1 * var(--space-2));
	}
	.question {
		display: grid;
		gap: var(--space-1);
		max-width: 480px;
		margin-top: var(--space-3);
	}
	label {
		font: var(--t-label);
		color: var(--text-2);
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin-top: var(--space-2);
	}
	@media (max-width: 767px) {
		.go {
			justify-items: stretch;
		}
		.question,
		.two {
			max-width: none;
		}
	}
</style>
