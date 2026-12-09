<script lang="ts">
	/**
	 * The wrap-up card after a call (design §8.2). Not connected: one click ("Save and next"),
	 * with "Call again", "WhatsApp instead" and "Call back on…". Connected: the status buttons, a
	 * remark and the follow-up. While the provider has not said, both forms with a toggle.
	 * Escape in the card shrinks it to the pill, keeping what was chosen and typed; it is never closed
	 * until the call is saved. Owner: lane A.
	 */
	import { goto } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import { callItem } from '../calls/menu';
	import BookMeeting from '../google/BookMeeting.svelte';
	import SendBrochure from '../google/SendBrochure.svelte';
	import { repZone } from '../rep-zone';
	import { laterTodayBody, laterTodayText } from '../followups';
	import { whatsappItem } from '../whatsapp/menu';
	import { wrapUp, type PendingWrapUp } from '../wrapup.svelte';
	import { PEOPLE_MESSAGES } from './messages';
	import StatusPicker from './StatusPicker.svelte';
	import { followUpChips } from './status-picker';
	import type { PersonDetail, SetStatusBody, WrapUpResult } from './types';
	import {
		bodyFor,
		comesBackText,
		connectedHeading,
		destination,
		formFor,
		noAnswerHeading,
		saveDisabled,
		shrinksOn
	} from './wrapup-form';

	let { pending, person, expanded = true, onshrink }: {
		pending: PendingWrapUp;
		/** The person, once loaded. */
		person: PersonDetail | null;
		/** False while shrunk to the pill: the card stays, hidden, so nothing chosen is lost. */
		expanded?: boolean;
		onshrink: () => void;
	} = $props();

	const mutator = useMutator();
	const kind = $derived(formFor(pending.connected));
	let picked = $state<'no_answer' | 'connected'>('no_answer');
	const form = $derived<'no_answer' | 'connected'>(kind === 'either' ? picked : kind);
	let status = $state<SetStatusBody | null>(null);
	let remark = $state('');
	let callBackOpen = $state(false);
	let callBackDay = $state('');
	let error = $state('');
	let saving = $state(false);
	// The rep's own today and zone, not India's (review P10).
	const today = $derived(repZone.today());
	let heading: HTMLElement | undefined = $state();
	let picker: ReturnType<typeof StatusPicker> | undefined = $state();
	let card: HTMLElement | undefined = $state();

	$effect(() => {
		// A different pending call starts a fresh card.
		void pending.personId;
		void pending.callId;
		status = null;
		remark = '';
		callBackOpen = false;
		callBackDay = '';
		error = '';
	});
	$effect(() => {
		void form;
		status = null;
	});
	// Opening (or opening again from the pill) puts focus on the heading.
	$effect(() => {
		if (expanded) heading?.focus();
	});

	// The "Call back on…" choice of the no-answer form.
	$effect(() => {
		if (form === 'no_answer' && callBackOpen) {
			status = callBackDay ? { code: 'CB', follow_up_on: callBackDay } : null;
		}
	});

	const phone = $derived(person?.phones.find((p) => p.e164 === (pending.source && undefined)) ?? person?.phones.find((p) => p.is_main) ?? person?.phones[0]);
	const personRef = $derived(
		person && {
			id: person.id,
			name: person.name,
			company_name: person.company_name,
			do_not_contact: person.do_not_contact,
			whatsapp_opt_out: person.whatsapp_opt_out
		}
	);
	const phoneRef = $derived(phone && { id: phone.id, e164: phone.e164, is_main: phone.is_main, valid: phone.valid });
	const wa = $derived(personRef && phoneRef ? whatsappItem(personRef, phoneRef) : null);
	const disabled = $derived(saveDisabled(form, { expanded: true, saving }, status));

	/** Save; `after` runs once saved (instead of moving to the next person). With `later`, the
	 *  call is saved as a call-back later today (the server picks the time). */
	async function save(after?: () => void, later = false) {
		if (disabled && !after && !later) return;
		if (saving) return;
		error = '';
		saving = true;
		const body = later ? laterTodayBody(pending, remark) : bodyFor(pending, form, { status, remark }, null);
		const r = await mutator.run<WrapUpResult>(
			() => sendJson(fetch, 'POST', `/api/sales/people/${pending.personId}/wrap-up`, body),
			{
				done: (d) =>
					later && d
						? laterTodayText({ follow_up_on: d.follow_up_on ?? null, follow_up_time: d.follow_up_time ?? null }, new Date(), repZone.zone)
						: form === 'no_answer' && d
							? comesBackText(d, repZone.zone) || 'Call saved'
							: 'Call saved',
				messages: PEOPLE_MESSAGES,
				onOk: (d) => {
					wrapUp.close();
					if (after) return after();
					const to = d ? destination(d) : null;
					if (to) void goto(to);
				}
			}
		);
		saving = false;
		if (r.status === 'error') {
			error = r.message;
			// Saved already (a double click, a retry): nothing is left to wrap up.
			if (r.code === 'already_wrapped_up') wrapUp.close();
		}
	}

	function callAgain() {
		if (!personRef || !phoneRef) return;
		void save(() => callItem(personRef, phoneRef).run());
	}
	function whatsappInstead() {
		void save(() => wa?.run());
	}
	function onkey(e: KeyboardEvent) {
		if (!expanded) return;
		const inCard = !!card && e.target instanceof Node && card.contains(e.target);
		if (shrinksOn(e, inCard)) {
			e.preventDefault();
			onshrink();
		}
	}
</script>

<svelte:window onkeydown={onkey} />

<div class="card" role="dialog" aria-modal="false" aria-labelledby="wrapup-h" hidden={!expanded} bind:this={card} data-testid="wrapup-card">
	<h2 id="wrapup-h" tabindex="-1" bind:this={heading}>
		{#if form === 'no_answer'}
			{noAnswerHeading(person?.name ?? 'this person', person ? person.tries + 1 : null)}
		{:else}
			{connectedHeading(person?.name ?? 'this person', null)}
		{/if}
	</h2>

	{#if kind === 'either'}
		<div class="toggle" role="group" aria-label="How did the call end?">
			<button type="button" class="btn quiet" aria-pressed={picked === 'no_answer'} onclick={() => (picked = 'no_answer')} data-testid="toggle-no-answer">No answer</button>
			<button type="button" class="btn quiet" aria-pressed={picked === 'connected'} onclick={() => (picked = 'connected')} data-testid="toggle-connected">Connected</button>
		</div>
	{/if}

	{#if form === 'no_answer'}
		<p class="line">{person && person.status !== 'UNKNOWN' && person.status !== 'NR' && person.status !== 'NC' && person.status !== 'FU' ? `Stays ${person.status}.` : 'Set to NR · No response.'}</p>
		{#if callBackOpen}
			<div class="callback" data-testid="callback">
				{#each followUpChips(today) as c (c.label)}
					<button type="button" class="btn quiet" aria-pressed={callBackDay === c.date} onclick={() => (callBackDay = c.date)}>{c.label}</button>
				{/each}
				<DatePicker bind:value={callBackDay} label="Call back on" min={today} {today} placeholder="Pick date" />
			</div>
		{/if}
		<div class="actions">
			<button type="button" class="btn" aria-disabled={disabled} onclick={() => save()} data-testid="wrapup-save">Save and next</button>
			<button type="button" class="btn quiet" aria-disabled={saving || !personRef} onclick={callAgain} data-testid="call-again">Call again</button>
			<button type="button" class="btn quiet" aria-disabled={saving || !wa || wa.disabled} title={wa ? undefined : 'WhatsApp is not set up yet'} onclick={whatsappInstead} data-testid="whatsapp-instead">WhatsApp instead</button>
			<button type="button" class="btn quiet" aria-pressed={callBackOpen} onclick={() => (callBackOpen = !callBackOpen)} data-testid="call-back-on">Call back on…</button>
		</div>
	{:else}
		<!-- Onboarding the company from here leaves the person at Company onboarded: the call is
			saved with that status. -->
		<StatusPicker
			bind:this={picker}
			personId={pending.personId}
			current={person?.status ?? 'UNKNOWN'}
			companyId={person?.company_id ?? null}
			draft={(b) => (status = b)}
			onboarded={() => (status = { code: 'CO' })}
		/>
		<label class="remark"
			>Remark
			<textarea class="input" rows="2" bind:value={remark} maxlength="4000" data-testid="wrapup-remark"></textarea>
		</label>
		<div class="actions">
			<!-- The booking sets MS with its time (design §8.8): the picker shows MS chosen, so the card
				shows what it will save; without the picker, the status is set here. -->
			<BookMeeting
				personId={pending.personId}
				onbooked={(m) => {
					if (!picker?.showBooked(m.at)) status = { code: 'MS', meeting_at: m.at };
				}}
			/>
			<SendBrochure personId={pending.personId} />
			<!-- A call-back with no exact time: back on the list a few hours on, or the next working
				morning (the sales lead's setting). Saves and moves on. -->
			<button
				type="button"
				class="btn quiet"
				aria-disabled={saving}
				title="Call back later today. Saves the call and moves on."
				onclick={() => save(undefined, true)}
				data-testid="later-today">Later today</button
			>
			<button type="button" class="btn" aria-disabled={disabled} onclick={() => save()} data-testid="wrapup-save">Save and next</button>
		</div>
	{/if}
	{#if error}<FormMessage message={error} />{/if}
</div>

<style>
	.card {
		position: fixed;
		right: var(--space-4);
		bottom: var(--space-4);
		z-index: 40;
		display: grid;
		gap: var(--space-3);
		width: min(34rem, calc(100vw - 2 * var(--space-4)));
		max-height: calc(100dvh - 2 * var(--space-4));
		overflow-y: auto;
		padding: var(--space-4);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
		box-shadow: var(--shadow-float);
	}
	.card[hidden] {
		display: none;
	}
	h2 {
		margin: 0;
		font: var(--t-strong);
		color: var(--text-strong);
	}
	h2:focus {
		outline: none;
	}
	.line {
		margin: 0;
		color: var(--text-2);
	}
	.toggle,
	.callback,
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	[aria-pressed='true'] {
		border-color: var(--text-strong);
		background: var(--surface-3);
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
		.card {
			right: var(--space-2);
			bottom: var(--space-2);
			width: calc(100vw - 2 * var(--space-2));
		}
	}
</style>
