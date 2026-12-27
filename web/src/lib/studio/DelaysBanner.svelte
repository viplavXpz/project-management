<!--
	Delays and pauses on the studio's project page (owner decision, 18 Dec 2026). What the portal
	suggests when the client answered late or the studio is late, with one press to move the dates,
	keep them, or (the studio late on dates the client agreed) ask the client to approve; and the
	project's pause: "On hold since …", Resume, and the Pause dialog the "..." menu opens. Dates
	never move by themselves; the server works out every move.

	The client's lateness is said here and nowhere else on the page: what "Now" would offer about it
	(ask for a new date, record the answer, copy a message) is in the banner's "…" (`more`).
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import { usePhone } from '$lib/ui/width.svelte';
	import OverflowMenu from '$lib/ui/OverflowMenu.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import Dialog from '$lib/ui/Dialog.svelte';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { STATUS_SHAPE } from '$lib/ui/icons';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import {
		bannerPowers,
		deliveryMove,
		keepOnlyLine,
		moveRows,
		onHoldLine,
		refusedText,
		resumeLine,
		shown,
		suggestionLine,
		suggestionTitle,
		type DelaysView,
		type MoveView,
		type Suggestion
	} from './delays';

	let { id, client, lead = null, delays, today, readOnly = false, main = false, more = () => [], pausing = $bindable(false), resuming = $bindable(false) }: {
		id: string;
		/** The client company, as the sentences name it. */
		client: string;
		/** The project's Lead, named to a reader who may keep the dates but not move them. */
		lead?: string | null;
		delays: DelaysView | null;
		today: string;
		readOnly?: boolean;
		/** Moving the dates is what the page is about: its button is the main one. */
		main?: boolean;
		/** What else can be done about a suggestion, for its "…". */
		more?: (s: Suggestion) => MenuEntry[];
		/** The Pause and Resume dialogs (the "..." menu opens them). */
		pausing?: boolean;
		resuming?: boolean;
	} = $props();

	const m = useMutator();
	const screen = usePhone();
	const base = $derived(`/api/projects/${encodeURIComponent(id)}`);
	/** Move and Ask with `can_move` (the Lead, B19); Keep dates with `can_keep` (the team). */
	const may = $derived(bannerPowers(delays, readOnly));
	let message = $state('');
	let about = $state('');
	/** The studio-late dialog is open on this step: the day it now comes, and (agreed dates) why and
	 *  whether the client agreed. It goes when the suggestion does. */
	let datingOn = $state('');
	const dating = $derived(delays?.suggestions.find((s) => s.cause === 'studio_late' && s.subject === datingOn) ?? null);

	/** Studio late: the day picked, and the moves worked out to it. */
	let expected = $state<Record<string, string>>({});
	let preview = $state<Record<string, Suggestion>>({});
	let reason = $state<Record<string, string>>({});
	/** "They agreed already": how, the day and what was said. The client reads all three. */
	let agreedVia = $state<Record<string, string>>({});
	let agreedOn = $state<Record<string, string>>({});
	let agreedNote = $state<Record<string, string>>({});

	const MESSAGES: Record<string, string> = {
		dates_changed: 'The plan changed meanwhile. The page now shows what would move.',
		not_suggested: 'This is no longer suggested. The page now shows what is.',
		needs_client: 'The client agreed these dates: ask them to approve the move.',
		plan_sent: 'The plan is with the client: move dates once they answer.',
		date_change_pending: 'A date change for a step here waits for the client.',
		reason_required: 'Say in a line why the date moves. The client reads it.',
		expected_on_past: 'Pick today or a later day.',
		not_late: 'Pick a day after the one it was due.',
		past_delivery: 'A step would land after delivery, so delivery has to move too.',
		too_many_days: 'That is more than the portal moves in one go. Change the dates by hand.',
		paused: 'The project is on hold. Resume it first.',
		days_changed: 'A day has passed since the dialog opened. Look at the days again.'
	};

	const shownSuggestion = (s: Suggestion): Suggestion => preview[s.subject] ?? s;
	// Fresh data (a live reload, or a 409 "the plan changed"): moves worked out against the old plan
	// go, and the day the person picked is kept and worked out again.
	$effect(() => {
		void delays;
		untrack(() => {
			preview = {};
			for (const s of delays?.suggestions ?? []) if (expected[s.subject]) void pickDay(s, expected[s.subject]);
		});
	});

	/** The moves on screen are for the picked day: only then may they be confirmed. */
	const workedOut = (s: Suggestion): boolean => !expected[s.subject] || shownSuggestion(s).expected_on === expected[s.subject];

	async function pickDay(s: Suggestion, day: string) {
		expected[s.subject] = day;
		delete preview[s.subject];
		if (!day) return;
		const failed = 'We could not work out the dates for that day. Pick it again.';
		if (message === failed) message = '';
		try {
			const res = await fetch(`${base}/delays?expected_on=${encodeURIComponent(day)}`);
			const v = res.ok ? ((await res.json()) as DelaysView) : null;
			// Another day was picked meanwhile: its own answer counts.
			if (expected[s.subject] !== day) return;
			const found = v?.suggestions.find((x) => x.subject === s.subject && x.cause === s.cause);
			if (found && found.expected_on === day) preview[s.subject] = found;
			else message = failed;
		} catch {
			if (expected[s.subject] === day) message = failed;
		}
	}

	/** True when it was done. */
	async function act(s: Suggestion, what: 'move' | 'before' | 'keep' | 'ask'): Promise<boolean> {
		if (m.busy || readOnly) return false;
		message = '';
		about = s.subject;
		if (what === 'ask' && agreedVia[s.subject] && !(agreedNote[s.subject] ?? '').trim()) {
			message = 'Write what was agreed. The client reads it.';
			return false;
		}
		const shownNow = shownSuggestion(s);
		const moves: MoveView[] = what === 'before' ? (shownNow.before_delivery ?? []) : shownNow.moves;
		const day = expected[s.subject] || shownNow.expected_on || undefined;
		const call =
			what === 'keep'
				? () => sendJson(fetch, 'POST', `${base}/delays/keep`, { cause: s.cause, subject: s.subject })
				: what === 'ask'
					? () =>
							sendJson(fetch, 'POST', `${base}/delays/ask`, {
								subject: s.subject,
								expected_on: day,
								shown: shown(moves),
								reason: (reason[s.subject] ?? '').trim() || `We need a little more time on ${s.milestone_name} to get it right.`,
								agreed: agreedVia[s.subject]
									? { via: agreedVia[s.subject], agreed_on: agreedOn[s.subject] || today, note: agreedNote[s.subject].trim() }
									: undefined
							})
					: () =>
							sendJson(fetch, 'POST', `${base}/delays/move`, {
								cause: s.cause,
								subject: s.subject,
								days: s.cause === 'client_late' ? shownNow.days : undefined,
								scope: what === 'before' ? 'before_delivery' : 'from_here',
								expected_on: s.cause === 'studio_late' ? day : undefined,
								shown: shown(moves)
							});
		const done =
			what === 'keep'
				? 'The dates stay as they are.'
				: what === 'ask'
					? agreedVia[s.subject]
						? 'The new dates are recorded as agreed.'
						: `Asked ${client} to approve the new dates.`
					: `Dates moved.${s.tells_client ? ` ${client} gets an email with the new dates.` : ''}`;
		const result = await m.run(call, { done, messages: MESSAGES });
		message = messageOf(result, { confirmed: true });
		if (result.status !== 'ok') return false;
		delete expected[s.subject];
		return true;
	}

	// ---- pause and resume
	let pauseReason = $state('');
	let pauseMessage = $state('');
	$effect(() => {
		if (pausing) pauseMessage = '';
	});
	let resumeMessage = $state('');
	$effect(() => {
		if (resuming) resumeMessage = '';
	});

	async function pauseNow() {
		if (m.busy) return;
		pauseMessage = '';
		const result = await m.run(() => sendJson(fetch, 'POST', `${base}/pause`, { reason: pauseReason.trim() || undefined }), {
			done: `On hold. ${client} gets an email.`,
			messages: { already_paused: 'It is on hold already.', project_delivered: 'The project is delivered: there is nothing to pause.' }
		});
		pauseMessage = messageOf(result, { confirmed: true });
		if (result.status === 'ok') {
			pausing = false;
			pauseReason = '';
		}
	}

	async function resumeNow(move: boolean) {
		if (m.busy || !delays?.resume) return;
		resumeMessage = '';
		const result = await m.run(
			() => sendJson(fetch, 'POST', `${base}/resume`, { move_dates: move, days: delays!.resume!.days }),
			{ done: move ? `Back on, dates moved. ${client} gets an email.` : `Back on. ${client} gets an email.`, messages: MESSAGES }
		);
		resumeMessage = messageOf(result, { confirmed: true });
		if (result.status === 'ok') resuming = false;
	}

	const VIAS = [
		{ value: '', label: 'Not yet: ask them in the portal' },
		{ value: 'call', label: 'On a call' },
		{ value: 'meeting', label: 'In a meeting' },
		{ value: 'email', label: 'By email' },
		{ value: 'whatsapp', label: 'On WhatsApp' },
		{ value: 'other', label: 'Some other way' }
	];

	/** Nothing typed for one ask is there for the next: an agreement is never carried over. */
	function closeDating() {
		for (const kept of [expected, preview, reason, agreedVia, agreedOn, agreedNote]) delete kept[datingOn];
		datingOn = '';
		message = '';
	}

	/** What the client hears of it; nothing when they were never sent a plan. */
	const told = (s: Suggestion): string =>
		s.asks_client
			? `${client} agreed these dates, so they move once ${client} approves. That is one press for them.`
			: s.tells_client
				? `${client} gets an email with the new dates.`
				: '';
</script>

{#snippet table(moves: MoveView[])}
	<div class="table-wrap">
		<table class="moves" data-testid="delay-moves">
			<thead><tr><th scope="col">Step</th><th scope="col">Now</th><th scope="col">New</th></tr></thead>
			<tbody>
				{#each moveRows(moves, today) as r (r.id)}
					<tr><td>{r.name}{#if r.agreed}{' '}<span class="dim">· agreed</span>{/if}</td><td>{r.from}</td><td class="new">{r.to}</td></tr>
				{/each}
			</tbody>
		</table>
	</div>
{/snippet}

{#snippet shape(kind: 'on_hold' | 'late' | 'at_risk')}
	<svg class={kind} width="14" height="14" viewBox="0 0 12 12" aria-hidden="true" focusable="false"><path d={STATUS_SHAPE[kind].fill} fill="currentColor" /></svg>
{/snippet}

<div id="delays" class:empty={!delays?.paused && !delays?.suggestions.length}>
{#if delays?.paused}
	<section class="hold" data-testid="on-hold" aria-label="On hold">
		<div>
			<h2>{@render shape('on_hold')}{onHoldLine(delays.paused.paused_on, today)}</h2>
			{#if delays.paused.reason}<p class="dim">“{delays.paused.reason}”</p>{/if}
			<p class="dim">No reminders go to {client}, and nothing counts as late while it is on hold.</p>
		</div>
		{#if delays.can_pause && delays.resume && !readOnly}
			<button type="button" class="btn quiet" onclick={() => (resuming = true)}>Resume…</button>
		{/if}
	</section>
{/if}

{#each delays?.suggestions ?? [] as s0, i (s0.cause + s0.subject)}
	{@const s = shownSuggestion(s0)}
	{@const look = main && i === 0 ? 'btn' : 'btn quiet'}
	{@const others = [...more(s0), { label: 'Change dates by hand', href: '/schedule' }]}
	<section class="banner" class:studio={s.cause === 'studio_late'} data-testid="delay-suggestion" data-cause={s.cause} aria-label={suggestionTitle(s, client, today)}>
		<div class="say">
		<h2>{@render shape(s.cause === 'studio_late' ? 'late' : 'at_risk')}{suggestionTitle(s, client, today)}</h2>
		<p>{suggestionLine(s, today)}</p>
		<p class="dim">{deliveryMove(s.moves, today)}</p>
		{#if s.blocked}
			<p class="why" data-testid="delay-blocked">{refusedText(s.blocked, client)}</p>
			{#if may.keep}
				<!-- The dates cannot move now; what is not about moving them still can be done. -->
				<div class="actions">
					<button type="button" class="btn quiet last" aria-disabled={m.busy} onclick={() => act(s0, 'keep')}>Keep dates</button>
					{#if more(s0).length > 0}<OverflowMenu label="More for {suggestionTitle(s, client, today)}" items={more(s0)} />{/if}
				</div>
				{#if !may.move}<p class="why" data-testid="delay-keep-only">{keepOnlyLine(lead, client)}</p>{/if}
			{/if}
		{:else if may.keep && !may.move}
			<!-- B19: keeping the dates is the team's; moving them or asking the client is the Lead's. -->
			<div class="actions">
				<button type="button" class="btn quiet last" aria-disabled={m.busy} onclick={() => act(s0, 'keep')}>Keep dates</button>
				{#if more(s0).length > 0}<OverflowMenu label="More for {suggestionTitle(s, client, today)}" items={more(s0)} />{/if}
			</div>
			<p class="why" data-testid="delay-keep-only">{keepOnlyLine(lead, client)}</p>
		{:else if may.move}
			<div class="actions">
				{#if s.cause === 'studio_late'}
					<button type="button" class={look} aria-disabled={m.busy} onclick={() => ((datingOn = s0.subject), (about = s0.subject), (message = ''))}>
						{s.asks_client ? `Ask ${client} to approve…` : 'Move dates…'}
					</button>
				{:else}
					<button type="button" class={look} aria-disabled={m.busy} onclick={() => act(s0, 'move')}>{s.arrived_on ? 'Move dates' : 'Move dates now'}</button>
					<button type="button" class="btn quiet" disabled={!s.before_delivery} aria-disabled={m.busy} onclick={() => act(s0, 'before')}>Move only steps before delivery</button>
				{/if}
				{#if may.keep}<button type="button" class="btn quiet last" aria-disabled={m.busy} onclick={() => act(s0, 'keep')}>Keep dates</button>{/if}
				<OverflowMenu label="More for {suggestionTitle(s, client, today)}" items={others} />
			</div>
			{#if s.cause === 'client_late' && !s.before_delivery && s.before_delivery_refused}
				<p class="why">{refusedText(s.before_delivery_refused, client)}</p>
			{/if}
			{#if told(s)}<p class="why">{told(s)}</p>{/if}
		{/if}
		{#if about === s.subject && datingOn !== s.subject}<FormMessage {message} />{/if}
		</div>
		<!-- The new dates beside the words; folded on a phone. -->
		{#if screen.phone !== true}<div class="moves-beside" class:until={screen.phone === null}>{@render table(s.moves)}</div>{/if}
		{#if screen.phone !== false}
			<details class:until={screen.phone === null}>
				<summary>See {s.moves.length === 1 ? 'the move' : `the ${s.moves.length} moves`}</summary>
				{@render table(s.moves)}
			</details>
		{/if}
	</section>
{/each}

</div>

{#if dating}
	{@const s0 = dating}
	{@const s = shownSuggestion(s0)}
	<Dialog open={true} onOpenChange={(o) => { if (!o) closeDating(); }} title="New date for {s.milestone_name}" dirty={!!(reason[s.subject]?.trim() || agreedNote[s.subject]?.trim())}>
		<div class="fields">
			<Field label="We now expect it" width="date">
				{#snippet children(a)}<DatePicker value={expected[s.subject] ?? s.expected_on ?? ''} min={today} label="We now expect it" onValueChange={(v) => pickDay(s0, v ?? '')} {...a.kit} />{/snippet}
			</Field>
			{#if s.asks_client}
				<Field label="Why, for {client}" optional width="full">
					{#snippet children(a)}<input class="input" type="text" maxlength="500" placeholder="We need a little more time on {s.milestone_name} to get it right." bind:value={reason[s.subject]} {...a.input} />{/snippet}
				</Field>
				<Field label="Did {client} agree already?" width="full">
					{#snippet children(a)}<Select value={agreedVia[s.subject] ?? ''} options={VIAS} onValueChange={(v) => (agreedVia[s.subject] = v)} {...a.kit} />{/snippet}
				</Field>
				{#if agreedVia[s.subject]}
					<Field label="When they agreed" width="date">
						{#snippet children(a)}<DatePicker value={agreedOn[s.subject] ?? today} max={today} label="When they agreed" onValueChange={(v) => (agreedOn[s.subject] = v)} {...a.kit} />{/snippet}
					</Field>
					<Field label="What was agreed, {client} reads it" width="full">
						{#snippet children(a)}<input class="input" type="text" maxlength="300" bind:value={agreedNote[s.subject]} {...a.input} />{/snippet}
					</Field>
				{/if}
			{/if}
		</div>
		{@render table(s.moves)}
		{#if told(s)}<p class="dim">{told(s)}</p>{/if}
		<FormMessage {message} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={closeDating}>Cancel</button>
			<button type="button" class="btn" disabled={!workedOut(s0)} aria-disabled={m.busy ? 'true' : undefined} onclick={async () => { if (await act(s0, s.asks_client ? 'ask' : 'move')) closeDating(); }}>
				{s.asks_client ? (agreedVia[s.subject] ? 'Record the new dates' : `Ask ${client} to approve`) : 'Move dates'}
			</button>
		</div>
	</Dialog>
{/if}

<Dialog bind:open={pausing} title="Put the project on hold?" dirty={!!pauseReason.trim()}>
	<p>Reminders to {client} stop and nothing counts as late. Work and reviews can go on as normal. When you resume, you choose whether the open dates move by the time it was on hold.</p>
	<Field label="Reason, {client} reads it" optional width="full">
		{#snippet children(a)}<textarea class="input" maxlength="200" rows="3" bind:value={pauseReason} {...a.input}></textarea>{/snippet}
	</Field>
	<p class="dim">{client} gets an email.</p>
	<FormMessage message={pauseMessage} />
	<div class="ui-dialog__actions">
		<button type="button" class="btn quiet" onclick={() => (pausing = false)}>Cancel</button>
		<button type="button" class="btn" aria-disabled={m.busy ? 'true' : undefined} onclick={pauseNow}>Put on hold</button>
	</div>
</Dialog>

{#if delays?.resume && delays.paused}
	<Dialog bind:open={resuming} title="Pick the project up again">
		<p data-testid="resume-line">{resumeLine(delays.paused.paused_on, delays.resume.days, today, delays.resume.moves.length > 0 && !delays.resume.blocked)}</p>
		{#if delays.resume.moves.length > 0}
			{@render table(delays.resume.moves)}
			<p class="dim">{deliveryMove(delays.resume.moves, today)}. {client} gets an email.</p>
		{/if}
		{#if delays.resume.blocked}<p class="why">{refusedText(delays.resume.blocked, client)}</p>{/if}
		<FormMessage message={resumeMessage} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (resuming = false)}>Cancel</button>
			<button type="button" class="btn" class:quiet={delays.resume.moves.length > 0 && !delays.resume.blocked} aria-disabled={m.busy ? 'true' : undefined} onclick={() => resumeNow(false)}>Resume, keep dates</button>
			{#if delays.resume.moves.length > 0 && !delays.resume.blocked}
				<button type="button" class="btn" aria-disabled={m.busy ? 'true' : undefined} onclick={() => resumeNow(true)}>Resume and move dates</button>
			{/if}
		</div>
	</Dialog>
{/if}

<style>
	#delays {
		display: grid;
		gap: var(--space-4);
		min-width: 0;
		scroll-margin-top: calc(var(--top) + var(--space-4));
	}
	/* Still there for a link to it, without a gap of its own. */
	#delays.empty {
		margin-bottom: calc(-1 * var(--space-4));
	}
	.banner,
	.hold {
		background: var(--surface-1);
		border: 1px solid var(--border);
		border-left: 4px solid var(--warning);
		border-radius: var(--radius-card);
		padding: var(--space-4) var(--space-5);
	}
	.banner {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		align-items: start;
		gap: var(--space-2) var(--space-6);
	}
	.say {
		min-width: 0;
	}
	.banner.studio {
		border-left-color: var(--danger);
	}
	.hold {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		justify-content: space-between;
		align-items: center;
	}
	h2 {
		display: flex;
		align-items: baseline;
		gap: var(--space-2);
		font: var(--t-head);
		color: var(--text-strong);
		margin: 0 0 var(--space-1);
	}
	p {
		margin: 0 0 var(--space-2);
	}
	.dim {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	h2 > svg {
		flex: none;
		color: var(--warning);
	}
	h2 > svg.late {
		color: var(--danger);
	}
	.fields {
		display: grid;
		gap: var(--space-3);
		margin: var(--space-3) 0;
	}
	.table-wrap {
		max-width: 100%;
		overflow-x: auto;
	}
	.banner,
	.hold {
		min-width: 0;
		max-width: 100%;
		box-sizing: border-box;
		overflow-wrap: anywhere;
		/* Nothing inside pushes the page sideways (the padding leaves the focus rings room); the
		   banner holds its controls' positioned parts too. */
		position: relative;
		overflow-x: clip;
	}
	.fields :global(input),
	.fields :global(button) {
		max-width: 100%;
		box-sizing: border-box;
	}
	.moves-beside .moves {
		margin: 0;
	}
	.moves {
		border-collapse: collapse;
		margin: var(--space-3) 0 var(--space-2);
		font: var(--t-label);
	}
	.moves th,
	.moves td {
		text-align: left;
		padding: var(--space-1) var(--space-4) var(--space-1) 0;
		color: var(--text);
	}
	.moves th {
		color: var(--text-2);
		font-weight: 500;
	}
	.moves .new {
		color: var(--text-strong);
		font-weight: 600;
	}
	summary {
		font: var(--t-label);
		color: var(--text);
		cursor: pointer;
		width: fit-content;
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin-top: var(--space-2);
	}
	.why {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	textarea.input {
		width: 100%;
		min-height: 72px;
	}
	@media (max-width: 767px) {
		.banner {
			grid-template-columns: minmax(0, 1fr);
			padding: var(--space-4);
		}
		.moves-beside.until {
			display: none;
		}
		.actions > :global(.btn:not(.icon)) {
			flex: 1 1 100%;
		}
		/* "…" beside it, not alone on a line. */
		.actions > .btn.last {
			flex: 1 1 60%;
		}
		summary {
			display: flex;
			align-items: center;
			min-height: var(--hit);
		}
	}
	@media (min-width: 768px) {
		details.until {
			display: none;
		}
	}
</style>
