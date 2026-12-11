<script lang="ts">
	/**
	 * The outcome form of the lead page (sales redesign, Part 3), in place of the floating wrap-up
	 * card. "What happened?": the quick statuses by name, "More" for the rest. After a call it opens
	 * by itself with focus in it; a rep can also open it by hand ("Log an outcome", no call).
	 *
	 * - Not connected: one press, "No answer" (NR, counts the try, sets the retry), with Call
	 *   again, WhatsApp instead and Call back on…
	 * - Connected (or by hand): a status, the follow-up (Later today, Tomorrow, 3 days, Next week,
	 *   Pick; a time), the meeting, the reason, a remark, Send brochure, Book meeting.
	 * - Keys while it has focus: 1 to 6 pick a quick status, T tomorrow, L later today,
	 *   Ctrl+Enter save and next. Escape is ignored while the outcome is unsaved.
	 * - If the status was removed meanwhile the server refuses; the sentence shows and what was
	 *   typed stays (review focus 2).
	 */
	import { goto, invalidateAll } from '$app/navigation';
	import { onMount, tick } from 'svelte';
	import { timeOptions } from '$lib/admin/hours';
	import { api, sendJson } from '$lib/api/client';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import { callItem } from '../calls/menu';
	import { nextAfter } from '../day/today';
	import BookMeeting from '../google/BookMeeting.svelte';
	import SendBrochure from '../google/SendBrochure.svelte';
	import OnboardFor from '../lead/OnboardFor.svelte';
	import { ONBOARD_TEXT, statusChoice } from '../lead/onboard';
	import { laterTodayText } from '../followups';
	import { repZone } from '../rep-zone';
	import { whatsappItem } from '../whatsapp/menu';
	import { wrapUp, type PendingWrapUp } from '../wrapup.svelte';
	import { PEOPLE_MESSAGES } from './messages';
	import {
		afterRefusal,
		escapeAction,
		followChips,
		outcomeKey,
		refusalText,
		saveReady,
		saveWhy,
		savePlan,
		statusKeys
	} from './outcome';
	import { loadStatuses } from './statuses';
	import {
		EMPTY_INPUT,
		MISSING_TEXT,
		bookedMeeting,
		buildStatusBody,
		moreStatuses,
		quickStatuses,
		reasonNeeded,
		type StatusInput
	} from './status-picker';
	import type { PersonDetail, SetStatusBody, StatusDef, WrapUpResult } from './types';
	import { comesBackText, formFor, noAnswerHeading } from './wrapup-form';

	let { person, pending = null, onclose, next: queueNext, onsave, dirty: isDirty = $bindable(false) }: {
		/** Something is typed or chosen (the phone sheet then ignores Escape). */
		dirty?: boolean;
		/** The calling layout: where Save and next goes, asked once the outcome is saved (the
		 *  queue's next lead, or null after the last one: the page stays). Without it, the
		 *  server's next (a call's wrap-up) or Today's first other lead (by hand). */
		next?: (personId: string) => Promise<string | null>;
		/** A save of this person's outcome begins (the calling layout notes where the lead was). */
		onsave?: (personId: string) => void;
		person: PersonDetail;
		/** The call waiting for its outcome, when there is one for this person. */
		pending?: PendingWrapUp | null;
		/** Close a form opened by hand (not offered while a call waits). */
		onclose?: () => void;
	} = $props();

	const mutator = useMutator();
	const kind = $derived(formFor(pending?.connected));
	let picked = $state<'no_answer' | 'connected'>('no_answer');
	const form = $derived<'no_answer' | 'connected'>(!pending ? 'connected' : kind === 'either' ? picked : kind);

	let defs = $state<StatusDef[]>([]);
	let reasons = $state<string[]>([]);
	let chosen = $state<StatusDef | null>(null);
	let input = $state<StatusInput>({ ...EMPTY_INPUT });
	let later = $state(false);
	let remark = $state('');
	let callBackOpen = $state(false);
	let callBackDay = $state('');
	let error = $state('');
	let saving = $state(false);
	let moreValue = $state('');
	let onboarding = $state<string | null>(null);
	let heading: HTMLElement | undefined = $state();
	let root: HTMLElement | undefined = $state();

	const zone = $derived(repZone.zone);
	const today = $derived(repZone.today());
	const chips = $derived(followChips(today));

	onMount(() => {
		void loadStatuses(fetch)
			.then((s) => {
				defs = s.statuses;
				reasons = s.lost_reasons;
			})
			.catch(() => {});
	});

	// A different person or call starts a fresh form; the focus goes into it. Keyed on the ids, not
	// the objects: the page reloads the same person after a meeting is booked from this form, and
	// that must not wipe what the rep chose (the booked meeting, the remark).
	const personId = $derived(person.id);
	const callId = $derived(pending?.callId);
	$effect(() => {
		void personId;
		void callId;
		chosen = null;
		input = { ...EMPTY_INPUT };
		later = false;
		remark = '';
		callBackOpen = false;
		callBackDay = '';
		error = '';
		void tick().then(() => heading?.focus());
	});
	$effect(() => {
		void form;
		chosen = null;
		later = false;
	});
	// The "Call back on…" choice of the no-answer form.
	$effect(() => {
		if (form === 'no_answer' && callBackOpen) {
			chosen = callBackDay ? (defs.find((d) => d.code === 'CB') ?? null) : null;
			input = { ...EMPTY_INPUT, followUpOn: callBackDay };
		}
	});

	const quick = $derived(quickStatuses(defs));
	const more = $derived(moreStatuses(defs).filter((d) => !quick.some((q) => q.code === d.code)));
	const keys = $derived(statusKeys(quick.length));
	const needsDetail = $derived(
		chosen !== null && (chosen.needs_follow_up || chosen.lane === 'meeting' || (chosen.lane === 'closed' && reasonNeeded(person.status, chosen)))
	);
	const isCallBack = $derived(chosen?.code === 'CB');
	const built = $derived(chosen ? buildStatusBody(chosen, $state.snapshot(input), person.status, zone) : null);
	const statusBody = $derived<SetStatusBody | null>(built && built.ok ? built.body : null);
	// Later today lets the server choose the time; it is a call-back, so only with CB.
	const laterNow = $derived(later && isCallBack);
	const ready = $derived(saveReady({ form, hasStatus: statusBody !== null, later: laterNow, saving }));
	// The words beside a greyed Save and next. Not drawn while the same sentence is the error under
	// the form (pressing the greyed button says it there), so it is never twice on the page.
	const why = $derived(saveWhy({ form, ready, saving, missing: built && !built.ok && !laterNow ? MISSING_TEXT[built.error] : null }));
	const whyShown = $derived(why !== '' && why !== error);
	const dirty = $derived(chosen !== null || remark.trim() !== '' || later);
	$effect(() => {
		isDirty = dirty;
	});

	const mainPhone = $derived(person.phones.find((p) => p.is_main) ?? person.phones[0]);
	const personRef = $derived({
		id: person.id,
		name: person.name,
		company_name: person.company_name,
		do_not_contact: person.do_not_contact,
		whatsapp_opt_out: person.whatsapp_opt_out
	});
	const phoneRef = $derived(mainPhone && { id: mainPhone.id, e164: mainPhone.e164, is_main: mainPhone.is_main, valid: mainPhone.valid });
	const wa = $derived(phoneRef ? whatsappItem(personRef, phoneRef) : null);

	function pick(def: StatusDef) {
		const choice = statusChoice(def.code, person.company_id);
		if (choice !== 'status') {
			chosen = null;
			error = choice === 'no_company' ? ONBOARD_TEXT.no_company : '';
			if (choice === 'onboard') onboarding = person.company_id ?? null;
			return;
		}
		chosen = def;
		input = { ...EMPTY_INPUT };
		later = false;
		error = '';
	}
	function pickMore(code: string) {
		const def = defs.find((d) => d.code === code);
		moreValue = '';
		if (def) pick(def);
	}
	/** T and L work before any status is chosen: they mean a call-back on that day. */
	function followStatus(): boolean {
		if (chosen?.needs_follow_up) return true;
		const cb = defs.find((d) => d.code === 'CB');
		if (!cb) return false;
		pick(cb);
		return chosen !== null;
	}
	function chip(c: { date: string; later: boolean }) {
		if (!followStatus()) return;
		input.followUpOn = c.date;
		input.followUpTime = '';
		later = c.later && chosen?.code === 'CB';
	}
	function setDay(d: string) {
		input.followUpOn = d;
		later = false;
	}

	/** Save and next. `after` runs once saved instead of moving to the next lead. */
	async function save(after?: () => void) {
		if (saving) return;
		if (!after && !ready) {
			if (built && !built.ok) error = MISSING_TEXT[built.error];
			else if (form === 'connected') error = PEOPLE_MESSAGES.status_required;
			return;
		}
		error = '';
		if (built && !built.ok && !laterNow) {
			error = MISSING_TEXT[built.error];
			return;
		}
		saving = true;
		onsave?.(person.id);
		const plan = savePlan({
			pending,
			form,
			status: laterNow ? null : statusBody,
			later: laterNow,
			remark,
			today
		});
		let to: string | null | undefined;
		let ok = false;
		if (plan.kind === 'wrapup' && pending) {
			const r = await mutator.run<WrapUpResult>(
				() => sendJson(fetch, 'POST', `/api/sales/people/${pending.personId}/wrap-up`, plan.body),
				{
					done: (d) =>
						laterNow && d
							? laterTodayText({ follow_up_on: d.follow_up_on ?? null, follow_up_time: d.follow_up_time ?? null }, new Date(), zone)
							: form === 'no_answer' && d
								? comesBackText(d, zone) || 'Call saved'
								: 'Call saved',
					messages: PEOPLE_MESSAGES,
					onOk: (d) => {
						to = d?.next_person_id ? `/sales/people/${d.next_person_id}` : null;
					}
				}
			);
			ok = r.status === 'ok';
			if (r.status === 'error') failed(r.code ?? '', r.message);
			// Saved already (a double click, a retry): nothing is left to wrap up.
			if (r.status === 'error' && r.code === 'already_wrapped_up') wrapUp.close();
		} else if (plan.kind === 'manual') {
			ok = true;
			if (plan.status) {
				const r = await mutator.run(() => sendJson(fetch, 'POST', `/api/sales/people/${person.id}/status`, plan.status), {
					done: 'Outcome saved',
					messages: PEOPLE_MESSAGES
				});
				ok = r.status === 'ok';
				if (r.status === 'error') failed(r.code ?? '', r.message);
			}
			if (ok && plan.note) {
				// One "Outcome saved" is enough: the note has no toast of its own.
				const r = await mutator.run(() => sendJson(fetch, 'POST', `/api/sales/people/${person.id}/notes`, { text: plan.note }), {
					messages: PEOPLE_MESSAGES
				});
				if (r.status === 'error') {
					ok = false;
					error = r.message;
				}
			}
			if (ok && !queueNext) to = await nextLead();
		}
		if (ok && !after && queueNext) to = await queueNext(person.id);
		saving = false;
		if (!ok) return;
		// Only the outcome this form saved: a call to another lead still waiting stays waiting.
		if (pending || wrapUp.pending?.personId === person.id) wrapUp.close();
		if (after) return after();
		if (to) void goto(to);
		else {
			onclose?.();
			void invalidateAll();
		}
	}

	function failed(code: string, message: string) {
		error = refusalText(code) ?? message;
		const d = afterRefusal(
			{ code: chosen?.code ?? null, remark, followOn: input.followUpOn, followTime: input.followUpTime, later },
			code
		);
		if (d.code === null && chosen) {
			// The status is gone: unpick it, keep the rest, and read the list again.
			chosen = null;
			void loadStatuses(fetch, true).then((s) => (defs = s.statuses)).catch(() => {});
		}
	}

	/** Who is next in the queue, for an outcome logged by hand. */
	async function nextLead(): Promise<string | null> {
		try {
			const res = await api(fetch, '/api/sales/today');
			if (!res.ok) return null;
			const next = nextAfter((await res.json()) as { sections: { items: { person_id: string }[] }[] }, person.id);
			return next ? `/sales/people/${next}` : null;
		} catch {
			return null;
		}
	}

	function callAgain() {
		if (!phoneRef) return;
		void save(() => callItem(personRef, phoneRef).run());
	}
	function whatsappInstead() {
		void save(() => wa?.run());
	}

	const isText = (t: EventTarget | null) =>
		t instanceof HTMLElement &&
		(t instanceof HTMLTextAreaElement ||
			(t instanceof HTMLInputElement && !['checkbox', 'radio', 'button', 'submit'].includes(t.type)) ||
			t.isContentEditable ||
			t.getAttribute('role') === 'combobox' ||
			t.getAttribute('aria-haspopup') === 'listbox');

	function onkey(e: KeyboardEvent) {
		if (!root || !(e.target instanceof Node) || !root.contains(e.target)) return;
		if (e.key === 'Escape') {
			if (e.defaultPrevented) return;
			if (escapeAction({ pending: pending !== null, dirty }) === 'ignore') e.preventDefault();
			else onclose?.();
			return;
		}
		const a = outcomeKey(e, isText(e.target));
		if (!a) return;
		e.preventDefault();
		if (a.type === 'save') void save();
		else if (form !== 'connected') return;
		else if (a.type === 'status') {
			const def = quick[a.index];
			if (def) pick(def);
		} else if (a.type === 'tomorrow') chip(chips[1]);
		else chip(chips[0]);
	}

	const times = $derived(timeOptions([input.followUpTime, input.meetingTime].filter(Boolean)));
</script>

<svelte:window onkeydown={onkey} />

<OnboardFor bind:companyId={onboarding} ondone={() => (chosen = null)} />

<section class="form" bind:this={root} data-toast-clear aria-labelledby="outcome-h" data-testid="outcome-form">
	<h2 id="outcome-h" tabindex="-1" bind:this={heading}>
		{#if pending && form === 'no_answer'}
			{noAnswerHeading(person.name, person.tries + 1)}
		{:else if pending}
			Call ended · {person.name}
		{:else}
			Log an outcome
		{/if}
	</h2>

	{#if pending && kind === 'either'}
		<div class="toggle" role="group" aria-label="How did the call end?">
			<button type="button" class="btn quiet" aria-pressed={picked === 'connected'} onclick={() => (picked = 'connected')} data-testid="toggle-connected">Answered</button>
			<button type="button" class="btn quiet" aria-pressed={picked === 'no_answer'} onclick={() => (picked = 'no_answer')} data-testid="toggle-no-answer">No answer</button>
		</div>
	{/if}

	{#if form === 'no_answer'}
		<p class="line">
			{person.status !== 'UNKNOWN' && person.status !== 'NR' && person.status !== 'NC' && person.status !== 'FU'
				? 'The status stays as it is. The try is counted.'
				: 'Set to No response. The try is counted and the next try is set for you.'}
		</p>
		{#if callBackOpen}
			<div class="chips" data-testid="callback">
				{#each chips.filter((c) => !c.later) as c (c.id)}
					<button type="button" class="btn quiet" aria-pressed={callBackDay === c.date} onclick={() => (callBackDay = c.date)}>{c.label}</button>
				{/each}
				<DatePicker bind:value={callBackDay} label="Call back on" min={today} {today} placeholder="Pick" />
			</div>
		{/if}
		<div class="actions">
			{#if whyShown}<span class="reason" id="wrapup-why">{why}</span>{/if}
			<button type="button" class="btn" aria-disabled={!ready} aria-describedby={whyShown ? 'wrapup-why' : undefined} onclick={() => save()} data-testid="wrapup-save">Save and next <kbd>Ctrl+Enter</kbd></button>
			<button type="button" class="btn quiet" aria-disabled={saving || !phoneRef} onclick={callAgain} data-testid="call-again">Call again</button>
			<button type="button" class="btn quiet" aria-disabled={saving || !wa || wa.disabled} title={wa ? undefined : 'WhatsApp is not set up yet'} onclick={whatsappInstead} data-testid="whatsapp-instead">WhatsApp instead</button>
			<button type="button" class="btn quiet" aria-pressed={callBackOpen} onclick={() => (callBackOpen = !callBackOpen)} data-testid="call-back-on">Call back on…</button>
		</div>
	{:else}
		<p class="ask" id="what-happened">What happened?</p>
		<div class="statuses" role="group" aria-labelledby="what-happened" data-testid="status-picker">
			{#each quick as d, i (d.code)}
				<button
					type="button"
					class="btn quiet status"
					aria-pressed={chosen?.code === d.code}
					data-testid="status-{d.code}"
					onclick={() => pick(d)}
				>
					<span class="name">{d.label}</span>
					{#if keys[i]}<kbd class="hint" aria-hidden="true">{keys[i]}</kbd>{/if}
				</button>
			{/each}
			{#if more.length}
				<div class="more">
					<Select
						bind:value={moreValue}
						label="More statuses"
						placeholder="More…"
						options={more.map((d) => ({ value: d.code, label: d.label }))}
						onValueChange={pickMore}
						testid="status-more"
					/>
				</div>
			{/if}
		</div>

		{#if chosen && needsDetail}
			<div class="detail" data-testid="status-detail">
				<p class="what">{chosen.label}</p>
				{#if chosen.needs_follow_up}
					<div class="row" role="group" aria-label="Follow up">
						<span class="label">Follow up</span>
						<div class="chips">
							{#each chips as c, i (c.id)}
								<button
									type="button"
									class="btn quiet"
									aria-pressed={c.later ? laterNow : !later && input.followUpOn === c.date}
									data-testid="chip-{c.label}"
									onclick={() => chip(c)}
								>
									{c.label}
									{#if i < 2}<kbd class="hint" aria-hidden="true">{i === 0 ? 'L' : 'T'}</kbd>{/if}
								</button>
							{/each}
							<DatePicker value={input.followUpOn} onValueChange={setDay} label="Follow-up day" min={today} {today} placeholder="Pick" />
							{#if !laterNow}
								<div class="time">
									<Select bind:value={input.followUpTime} label="Follow-up time" placeholder="Any time" options={times} testid="follow-up-time" />
								</div>
							{/if}
						</div>
					</div>
				{/if}
				{#if chosen.lane === 'meeting'}
					<div class="row">
						<span class="label">Meeting</span>
						<div class="chips">
							<DatePicker bind:value={input.meetingDay} label="Meeting day" min={today} {today} placeholder="Pick day" />
							<div class="time">
								<Select bind:value={input.meetingTime} label="Meeting time" placeholder="Time" options={times} testid="meeting-time" />
							</div>
							<input class="input remarks" placeholder="Remarks" aria-label="Meeting remarks" bind:value={input.meetingRemarks} />
						</div>
					</div>
				{/if}
				{#if chosen.lane === 'closed' && reasonNeeded(person.status, chosen)}
					<div class="row">
						<label class="label" for="why-{person.id}">Why not going ahead</label>
						<div class="time wide">
							<Select id="why-{person.id}" bind:value={input.reason} placeholder="Choose a reason" options={reasons.map((r) => ({ value: r, label: r }))} testid="lost-reason" />
						</div>
					</div>
				{/if}
			</div>
		{/if}

		<label class="remark"
			>Remark
			<textarea class="input" rows="3" bind:value={remark} maxlength="4000" data-testid="wrapup-remark"></textarea>
		</label>
		<div class="extras">
			<SendBrochure personId={person.id} />
			<BookMeeting
				personId={person.id}
				onbooked={(m) => {
					const b = bookedMeeting(defs, input, m.at, zone);
					if (b) {
						chosen = b.def;
						input = b.input;
					}
				}}
			/>
		</div>
		<div class="actions">
			{#if whyShown}<span class="reason" id="wrapup-why">{why}</span>{/if}
			<button type="button" class="btn" aria-disabled={!ready} aria-describedby={whyShown ? 'wrapup-why' : undefined} onclick={() => save()} data-testid="wrapup-save">Save and next <kbd>Ctrl+Enter</kbd></button>
			{#if !pending && onclose}
				<button type="button" class="btn quiet" onclick={onclose} data-testid="outcome-close">Close</button>
			{/if}
		</div>
	{/if}
	{#if error}<FormMessage message={error} />{/if}
</section>

<style>
	.form {
		display: grid;
		gap: var(--space-3);
		min-width: 0;
		padding: var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
	}
	h2 {
		margin: 0;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	h2:focus {
		outline: none;
	}
	.line,
	.ask {
		margin: 0;
		color: var(--text-2);
	}
	.toggle,
	.chips,
	.actions,
	.extras {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	/* A name is never cut. Two columns only where each has room for a long name ("Discovery call
	   done") and its key; a narrower form (the 1280 px side column, a phone) takes one column. */
	.statuses {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(min(100%, 15rem), 1fr));
		gap: var(--space-2);
	}
	.status {
		justify-content: space-between;
		gap: var(--space-2);
		min-width: 0;
		text-align: start;
	}
	/* A studio's own status longer than the whole column wraps rather than being cut. */
	.status .name {
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.status kbd {
		flex: none;
	}
	[aria-pressed='true'] {
		border-color: var(--text-strong);
		background: var(--surface-3);
	}
	.more {
		min-width: 0;
	}
	/* The keys are shown on a screen with a keyboard; a touch screen has no use for them. */
	kbd {
		font: var(--t-tiny);
		color: var(--text-2);
		padding: 0 var(--space-1);
		border: 1px solid var(--border);
		border-radius: var(--radius-input, 4px);
		background: var(--surface-2);
	}
	@media (hover: none) {
		kbd {
			display: none;
		}
	}
	.detail {
		display: grid;
		gap: var(--space-3);
		padding: var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-2);
	}
	.what {
		margin: 0;
		font: var(--t-strong);
	}
	.row {
		display: grid;
		gap: var(--space-2);
	}
	.label {
		font: var(--t-label);
		color: var(--text-2);
	}
	.time {
		min-width: 9rem;
	}
	.time.wide {
		min-width: 12rem;
	}
	.remarks {
		flex: 1 1 10rem;
		min-width: 0;
	}
	.remark {
		display: grid;
		gap: var(--space-1);
		font: var(--t-label);
	}
	.remark textarea {
		width: 100%;
		resize: vertical;
	}
	@media (max-width: 767px) {
		.actions .btn {
			flex: 1 1 100%;
		}
	}
</style>
