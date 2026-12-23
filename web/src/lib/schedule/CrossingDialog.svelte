<script lang="ts">
	/**
	 * Past the client date (Plan 5 S3, D5). A change that would move a milestone's end past the
	 * date agreed with the client never moves it. Instead:
	 * - **Ask the client** raises a move request with a reason the client reads; the bar stays,
	 *   shows "Change waiting for the client", and lands where it was dropped once they agree.
	 * - **They already agreed** ("Record their agreement") asks how and when (`AgreedFields`, as in "Client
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
			route = '';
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
	const canGive = $derived(!choices.blocked && free.length > 0 && !!span);
	/** The ways this crossing can go for this person, in the order offered. */
	const routes = $derived<Route[]>([...(choices.ask ? ['ask' as const] : []), ...(choices.record ? ['record' as const] : []), ...(canGive ? ['give' as const] : [])]);
	type Route = 'ask' | 'record' | 'give';
	let route = $state<Route | ''>('');
	$effect(() => {
		if (!route || !routes.includes(route)) route = routes[0] ?? '';
	});
	const mainLabel = $derived(
		route === 'ask' ? 'Ask the client' : route === 'record' ? 'Record their agreement' : `Give it to ${free.find((f) => f.value === giveTo)?.label ?? 'them'}`
	);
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

	function go(event: SubmitEvent) {
		event.preventDefault();
		if (sending) return;
		if (route === 'ask') void ask();
		else if (route === 'record') {
			recording = true;
			message = '';
		} else if (route === 'give') {
			if (!giveTo) say('Choose who gets it.');
			else void give();
		}
	}
	async function ask() {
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

		<!-- The ways out as one choice and one main button named by it, in the footer (UI audit 23 Dec,
		     64: an orange "Ask the client" mid-dialog, three more actions under it, Cancel alone). -->
		<form class="choose" onsubmit={go} novalidate>
			{#if routes.length > 1}
				<fieldset class="routes">
					<legend class="sr-only">What to do</legend>
					{#if choices.ask}<label class="check"><input type="radio" name="crossing-route" value="ask" bind:group={route} />Ask the client</label>{/if}
					{#if choices.record}<label class="check"><input type="radio" name="crossing-route" value="record" bind:group={route} />They already agreed</label>{/if}
					{#if canGive}<label class="check"><input type="radio" name="crossing-route" value="give" bind:group={route} />Keep the client date: give it to someone free</label>{/if}
				</fieldset>
			{/if}

			{#if route === 'ask'}
				<div class="field">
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
				</div>
			{:else if route === 'record'}
				{#if current.needs.includes('extends_milestone')}<p class="hint">{extendsSentence(c, current.needs)}</p>{/if}
				<p class="hint">Next you say how and when they agreed.</p>
			{:else if route === 'give' && span}
				<div class="field">
					<Select label="Give it to" bind:value={giveTo} options={free} placeholder="Someone free…" />
					<p class="hint">Free on {formatRange(span.start, span.end)}. The dates stay as they are.</p>
				</div>
			{/if}

			<FormMessage {message} {attempt} />

			{#if split && !choices.blocked}
				<p class="muted"><a href={projectLink}>Split it into tasks <Icon path={ARROW_RIGHT} size={16} /></a></p>
			{/if}

			<div class="ui-dialog__actions">
				<button type="button" class="btn quiet" aria-disabled={sending} onclick={close}>Cancel</button>
				{#if route}
					<button type="submit" class="btn" aria-disabled={sending}>{mainLabel}</button>
				{/if}
			</div>
		</form>
		{/if}
	</Dialog>
{/if}

<style>
	.choose {
		display: grid;
		gap: var(--space-3);
		margin-top: var(--space-3);
	}
	.routes {
		display: grid;
		margin: 0;
		padding: 0;
		border: 0;
	}
	.field {
		display: grid;
		gap: var(--space-1);
	}
	.field label {
		font: var(--t-label);
		color: var(--text-2);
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
	.choose p {
		margin: 0;
	}
	.record {
		display: grid;
		gap: var(--space-4);
	}
	.record p {
		margin: 0;
	}
	.muted {
		color: var(--text-2);
	}
</style>
