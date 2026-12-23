<script lang="ts">
	/**
	 * Past the client date (Plan 5 S3, D5). A change that would move a milestone's end past the
	 * date agreed with the client never moves it. Instead:
	 * - **Ask the client** raises a move request with a reason the client reads; the bar stays,
	 *   shows "Change waiting for the client", and lands where it was dropped once they agree.
	 * - **They already agreed: record it** asks how and when (`AgreedFields`, as in "Client
	 *   said…"); confirming records their agreement and moves the bar in the same save.
	 * - **Cancel** leaves everything where it was.
	 * Each choice shows only to someone the server says may make it; while the plan or another
	 * change waits for the client, neither shows and the dialog says why. Two small helps
	 * (owner answer 6): keep the client date and give the work to someone free on the bar's
	 * current days (P-2), or split it into tasks (a milestone without tasks only, P-6).
	 */
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { ARROW_RIGHT } from '$lib/ui/icons';
	import Select from '$lib/ui/Select.svelte';
	import AgreedFields from '$lib/said/AgreedFields.svelte';
	import Permanent from '$lib/said/Permanent.svelte';
	import { formatRange } from './dates';
	import type { ChangeFlow, Pending } from './change.svelte';
	import {
		blockedSentence,
		crossingChoices,
		crossingIntro,
		extendsSentence,
		offersSplit,
		reassignFrom,
		recordSummary
	} from './crossing';

	let {
		flow,
		names,
		freeIds,
		taskCount = () => 0
	}: {
		flow: ChangeFlow;
		names: ReadonlyMap<string, string>;
		/** Who has nothing booked on those working days (ids). */
		freeIds: (span: { start: string; end: string }) => string[];
		/** How many tasks a milestone has (from the loaded window). */
		taskCount?: (milestoneId: string) => number;
	} = $props();

	/** The bar the crossing is about: focus goes back to it, wherever the dialog was opened from. */
	let barKey = $state('');
	/** The crossing on screen. Kept while a choice is being sent (the flow clears its own). */
	let current = $state<Pending | null>(null);
	let open = $state(false);
	let sending = $state(false);
	let reason = $state('');
	let message = $state('');
	let attempt = $state(0);
	let giveTo = $state('');
	/** "They already agreed" was pressed: the dialog asks how and when. */
	let recording = $state(false);
	let agreement = $state<ReturnType<typeof AgreedFields>>();

	$effect(() => {
		const p = flow.pending;
		if (p?.crossing && !sending && p !== current) {
			current = p;
			barKey = p.bar.key;
			reason = '';
			message = '';
			giveTo = '';
			recording = false;
			open = true;
		}
	});

	const c = $derived(current?.crossing);
	const choices = $derived(c ? crossingChoices(c) : { ask: false, record: false, blocked: null });
	// Keeping the client date keeps the bar's dates: who is free is worked out over those (P-2).
	const span = $derived(current ? { start: current.bar.start, end: current.bar.end } : null);
	const split = $derived(current ? offersSplit(current.bar, taskCount(current.bar.id)) : false);
	const free = $derived.by(() => {
		if (!current || !span || !current.bar.canAssign) return [];
		const taken = new Set(current.bar.people);
		return freeIds(span)
			.filter((id) => !taken.has(id) && names.has(id))
			.map((id) => ({ value: id, label: names.get(id) as string }));
	});
	const projectLink = $derived(current && c ? `/projects/${current.bar.projectId}#milestone-${c.milestone}` : '');

	function close() {
		open = false;
		current = null;
		flow.cancel();
	}

	function say(text: string) {
		message = text;
		attempt++;
	}

	async function ask(event: SubmitEvent) {
		event.preventDefault();
		if (sending || !current?.crossing) return;
		if (!reason.trim()) {
			say('Write the reason the client will read.');
			return;
		}
		const p = current;
		sending = true;
		// With the consents the question named (a reassignment that ends someone's access is
		// written at once, so it is agreed to here too).
		const answer = await flow.submit(p.bar, p.parts, p.needs, { mode: 'ask', reason: reason.trim() });
		sending = false;
		if (answer?.kind === 'refused') {
			flow.pending = p;
			flow.error = null;
			say(answer.message);
			return;
		}
		open = false;
		current = null;
	}

	async function record(event: SubmitEvent) {
		event.preventDefault();
		if (sending || !current?.crossing) return;
		const agreed = await agreement?.agreed();
		if (!agreed) return;
		const p = current;
		message = '';
		sending = true;
		const outcome = await flow.record(agreed);
		sending = false;
		if (!outcome.done && outcome.keepOpen) {
			// Still the same question: what was typed stays.
			current = p;
			say(outcome.message);
			return;
		}
		open = false;
		current = null;
		// Closed as out of date: nothing moved, the schedule says why.
		if (flow.pending === p) flow.cancel();
	}

	async function give() {
		if (sending || !current || !giveTo) return;
		const p = current;
		sending = true;
		const answer = await flow.submit(p.bar, { assignee: { from: reassignFrom(p.bar, p.parts), to: giveTo } });
		sending = false;
		if (answer?.kind === 'refused') {
			flow.pending = p;
			flow.error = null;
			say(answer.message);
			return;
		}
		open = false;
		current = null;
	}
</script>

{#if current && c}
	<Dialog
		bind:open
		title={recording ? "Record the client's agreement" : 'Past the client date'}
		dismissible={!sending}
		class="crossing-dialog"
		returnFocus={() =>
			document.querySelector<HTMLElement>(`[data-timeline] [data-bar][data-key="${CSS.escape(barKey)}"]`)}
		onOpenChange={(o) => {
			if (!o) close();
		}}
	>
		{#if recording}
			<form class="record" onsubmit={record} novalidate>
				<p>{recordSummary(c)}{extendsSentence(c, current.needs) ? ` ${extendsSentence(c, current.needs)}` : ''}</p>
				<AgreedFields bind:this={agreement} />
				<FormMessage {message} {attempt} />
				<Permanent />
				<div class="ui-dialog__actions">
					<button type="button" class="btn quiet" aria-disabled={sending} onclick={() => !sending && ((recording = false), (message = ''))}>Go back</button>
					<button type="submit" class="btn" aria-disabled={sending}>{sending ? 'Recording' : 'Record and move'}</button>
				</div>
			</form>
		{:else}
		<p>{crossingIntro(c)} Nothing has moved yet.</p>

		{#if choices.blocked}
			<p>{blockedSentence(choices.blocked)}</p>
			<p><a href={projectLink}>Open {c.milestone_name} on the project page</a></p>
		{:else if !choices.ask && !choices.record}
			<p>
				Only someone who may ask the client can move this past the client date. It stays where it was.
			</p>
		{/if}

		{#if choices.ask}
			<form class="choice" onsubmit={ask} aria-labelledby="crossing-ask" novalidate>
				<h3 id="crossing-ask">Ask the client</h3>
				<label for="crossing-reason">Reason</label>
				<textarea
					id="crossing-reason"
					class="input"
					rows="2"
					maxlength="500"
					required
					aria-describedby="crossing-reason-hint"
					bind:value={reason}
				></textarea>
				<p id="crossing-reason-hint" class="hint">The client sees this reason.</p>
				<button type="submit" class="btn" aria-disabled={sending}>Ask the client</button>
			</form>
		{/if}

		{#if choices.record}
			<div class="choice">
				<h3>They already agreed</h3>
				{#if current.needs.includes('extends_milestone')}
					<p class="hint">{extendsSentence(c, current.needs)}</p>
				{/if}
				<button type="button" class="btn quiet" aria-disabled={sending} onclick={() => ((recording = true), (message = ''))}
					>They already agreed: record it</button
				>
			</div>
		{/if}

		<FormMessage {message} {attempt} />

		{#if !choices.blocked}
			<div class="help">
				{#if free.length && span}
					<p class="muted">Or keep the client date: give it to someone free on {formatRange(span.start, span.end)}:</p>
					<div class="give">
						<Select label="Give it to" bind:value={giveTo} options={free} placeholder="Someone free…" />
						<button type="button" class="btn quiet" aria-disabled={sending || !giveTo} onclick={give}
							>Give it to them</button
						>
					</div>
				{/if}
				{#if split}
					<p class="muted"><a href={projectLink}>Split it into tasks <Icon path={ARROW_RIGHT} size={16} /></a></p>
				{/if}
			</div>
		{/if}

		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" aria-disabled={sending} onclick={close}>Cancel</button>
		</div>
		{/if}
	</Dialog>
{/if}

<style>
	.choice {
		display: grid;
		gap: var(--space-2);
		margin-block: var(--space-3);
		padding-top: var(--space-3);
		border-top: 1px solid var(--border);
	}
	.choice h3 {
		margin: 0;
		font: var(--t-strong);
	}
	.choice .btn {
		justify-self: start;
	}
	/* The kit's field label, as in every other dialog (UI audit 23 Dec, no. 75). */
	.choice > label {
		margin-bottom: calc(-1 * var(--space-1));
		color: var(--text-2);
		font: var(--t-label);
	}
	.hint {
		margin: 0;
		color: var(--text-2);
		font: var(--t-label);
		font-weight: 400;
	}
	.record {
		display: grid;
		gap: var(--space-4);
	}
	.record p {
		margin: 0;
	}
	.help {
		margin-top: var(--space-3);
	}
	.give {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.muted {
		color: var(--text-2);
	}
</style>
