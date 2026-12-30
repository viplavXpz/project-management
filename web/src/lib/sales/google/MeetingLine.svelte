<script lang="ts">
	/**
	 * The person's meetings on the person page: when (the rep's time, and the person's beside it),
	 * the Meet link, and Move or Cancel for the rep whose calendar holds it. A coming meeting changed
	 * or cancelled in Google Calendar itself is read back (30 Dec) and says so under the line, with
	 * "Use the Google time" and "Put back" (or "Mark cancelled") for the rep who may move it.
	 * A meeting set with the status only (MS in the status picker) shows its time, with nothing to
	 * move or cancel. `version` reloads the line (a meeting was just booked). Under a booked
	 * meeting, who was invited (the client with their address, the organizer, the colleagues) and
	 * the reminders the lead will get; the sales manager and admins can cancel one. A booking Google
	 * never confirmed offers Book again (the same window, at its time) and Cancel meeting. Edit
	 * guests (the owner, 27 Dec) changes who is invited: colleagues, extra guests and the client's
	 * address; extra guests show by their address and stay when the meeting moves.
	 */
	import { page } from '$app/state';
	import { dayAt } from '$lib/format';
	import { onMount } from 'svelte';
	import { timeOptions } from '$lib/admin/hours';
	import { api, sendJson } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { MORE } from '$lib/ui/icons';
	import Select from '$lib/ui/Select.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { repZone } from '../rep-zone';
	import { CALENDAR_NOT_CONNECTED, NOT_CONFIRMED, clockIn, guestText, inputsFor, instantOf, movedText, oddHour, shownMeetings } from './book-meeting';
	import { WHY_NOT } from './composer';
	import { FROM_GOOGLE_MESSAGES, carryGoogleChanges, googleChangeText, putBackLabel, shouldRecheck } from './meeting-line';
	import BookMeeting from './BookMeeting.svelte';
	import EditGuests from './EditGuests.svelte';
	import type { Guest } from './book-meeting';
	import type { MeetingList } from './types';

	let { personId, fromStatus = null, version = 0 }: {
		personId: string;
		/** The meeting time and remarks set with the status (the person's `meeting_at`). */
		fromStatus?: { at: string; remarks?: string | null } | null;
		version?: number;
	} = $props();

	let list = $state<MeetingList | null>(null);
	let moving = $state<string | null>(null);
	/** Who was invited and the reminders, behind "Details" (29 Dec): the meeting is one line. */
	let open = $state(false);
	/** Move, Edit guests and Cancel meeting, behind the "…" beside the line. */
	let acting = $state(false);
	let date = $state('');
	let time = $state('');
	let message = $state('');
	const mutator = createMutator();
	/** Book again for a booking Google never confirmed: the window, at that booking's time. */
	let bookAgainOpen = $state(false);
	let again = $state({ date: '', time: '' });
	/** Edit guests: the meeting and its guests as they are. */
	let editOpen = $state(false);
	let editing = $state<{ id: string; guests: Guest[]; mine: boolean }>({ id: '', guests: [], mine: true });

	function editGuests(id: string, guests: Guest[] | undefined, mine: boolean) {
		editing = { id, guests: guests ?? [], mine };
		editOpen = true;
	}

	/** When this lead's meetings were last read back from Google (`recheck=1`), and for whom. */
	let rechecked: { person: string; at: number } | null = null;

	/** `recheck`: ask the server to read the coming meetings back from Google (the page opened,
	 *  or a meeting changed here); a live update asks only once a minute (review, 30 Dec). */
	async function load(recheck = true) {
		const person = personId;
		const last = rechecked?.person === person ? rechecked.at : null;
		const ask = shouldRecheck(recheck, last, Date.now());
		try {
			const res = await api(fetch, `/api/sales/meetings?person_id=${person}${ask ? '&recheck=1' : ''}`);
			if (!res.ok || person !== personId) return;
			const next = (await res.json()) as MeetingList;
			if (ask) rechecked = { person, at: Date.now() };
			list = ask ? next : carryGoogleChanges(list, next);
		} catch {
			// The line is extra; the person page still works without it.
		}
	}

	$effect(() => {
		void version;
		void personId;
		load();
	});
	onMount(() =>
		onLive(['sales_person'], (changes, reset) => {
			if (reset || changes.some((c) => c.s === personId)) load(false);
		})
	);

	const booked = $derived(shownMeetings(list, fromStatus));
	// Shown and moved in the rep's own zone (design §8.8; review P10).
	const zone = $derived(repZone.zone);
	const day = (at: Date) => dayAt(at, zone);
	const messages = { ...WHY_NOT, not_your_calendar: 'Only the rep whose calendar it is on can change it.', in_the_past: 'That time has already passed.', not_confirmed: NOT_CONFIRMED, calendar_not_connected: CALENDAR_NOT_CONNECTED };

	// The schedule is the sales manager's: reps read the reminders, they do not change them.
	const canCancelReminders = $derived(!!page.data.me?.sales_caps?.includes('sales.settings') && !page.data.me?.preview_of);
	const channelWord = (c: string) => (c === 'whatsapp' ? 'WhatsApp' : 'email');

	async function cancelReminder(meeting: string, reminder: string, what: string) {
		// Asked first (UX round 2, no. 13): one press cancelled it for good.
		const ok = await confirmAction({ title: `Cancel the ${what} reminder?`, body: 'The lead will not get it. It cannot be set again from here.', confirmLabel: 'Cancel reminder', cancelLabel: 'Keep it', danger: true });
		if (!ok) return;
		const r = await mutator.run(() => sendJson(fetch, 'DELETE', `/api/sales/meetings/${meeting}/reminders/${reminder}`), {
			done: 'Reminder cancelled',
			invalidate: false,
			messages: { not_found: 'That reminder has already gone or been cancelled.' },
			onOk: () => load()
		});
		message = messageOf(r);
	}

	function bookAgain(at: string) {
		again = inputsFor(new Date(at), zone);
		bookAgainOpen = true;
	}

	function startMove(id: string, at: string) {
		moving = id;
		({ date, time } = inputsFor(new Date(at), zone));
	}

	async function move(event: SubmitEvent, id: string) {
		event.preventDefault();
		const at = instantOf(date, time, zone);
		if (!at) return;
		const odd = oddHour(at, list?.person_time_zone, zone, 'Move');
		if (odd && !(await confirmAction({ title: odd, body: 'Google sends the new time to everyone invited.', confirmLabel: 'Move anyway', cancelLabel: 'Change the time' })))
			return;
		const r = await mutator.run<{ invitation_sent?: boolean | null }>(() => sendJson(fetch, 'PATCH', `/api/sales/meetings/${id}`, { at: at.toISOString() }), {
			done: (m) => movedText(m),
			invalidate: false,
			messages,
			onOk: () => {
				moving = null;
				load();
			}
		});
		message = messageOf(r);
	}

	/** What Google Calendar has for this meeting, when it is not the portal's (30 Dec). */
	const googleChange = (id: string | null) => (id ? (list?.meetings.find((x) => x.id === id)?.google_change ?? null) : null);

	/** The portal takes Google's time: nothing is sent to Google or to anyone invited. */
	async function useGoogleTime(id: string) {
		const r = await mutator.run(() => sendJson(fetch, 'POST', `/api/sales/meetings/${id}/from-google`, { take: 'time' }), {
			done: 'Meeting moved to the Google time. Nobody was sent anything',
			invalidate: false,
			messages: { ...messages, ...FROM_GOOGLE_MESSAGES },
			onOk: () => load()
		});
		message = messageOf(r);
		if (r.status === 'error') load();
	}

	/** The portal's own time, written back to Google (which tells everyone invited, as Move does). */
	async function putBack(id: string, at: string, minutes: number | null) {
		const when = new Date(at);
		const odd = oddHour(when, list?.person_time_zone, zone, 'Move');
		if (odd && !(await confirmAction({ title: odd, body: 'Google sends this time to everyone invited.', confirmLabel: 'Put it back anyway', cancelLabel: 'Keep the Google time' })))
			return;
		const r = await mutator.run<{ invitation_sent?: boolean | null }>(() => sendJson(fetch, 'PATCH', `/api/sales/meetings/${id}`, { at, ...(minutes ? { minutes } : {}) }), {
			done: (m) => movedText(m),
			invalidate: false,
			messages,
			onOk: () => load()
		});
		message = messageOf(r);
	}

	/** Cancelled in Google: the portal cancels it too, without asking Google again. */
	async function markCancelled(id: string) {
		if (!(await confirmAction({ title: 'Mark this meeting cancelled?', body: 'It was cancelled in Google. Its reminders stop. The status stays as it is.', confirmLabel: 'Mark cancelled', cancelLabel: 'Keep it' })))
			return;
		const r = await mutator.run(() => sendJson(fetch, 'POST', `/api/sales/meetings/${id}/from-google`, { take: 'cancelled' }), {
			done: 'Meeting marked cancelled',
			invalidate: false,
			messages: { ...messages, ...FROM_GOOGLE_MESSAGES },
			onOk: () => load()
		});
		message = messageOf(r);
		if (r.status === 'error') load();
	}

	async function cancel(id: string) {
		if (!(await confirmAction({ title: 'Cancel this meeting?', body: 'Google tells everyone invited. The status stays as it is.', confirmLabel: 'Cancel meeting', cancelLabel: 'Keep it', danger: true })))
			return;
		const r = await mutator.run(() => sendJson(fetch, 'DELETE', `/api/sales/meetings/${id}`), {
			done: 'Meeting cancelled',
			invalidate: false,
			messages,
			onOk: () => load()
		});
		message = messageOf(r);
	}
</script>

{#if booked.length > 0}
	<section class="meetings" aria-label="Meetings" data-testid="meeting-line">
		{#each booked as m (m.id ?? m.at)}
			{@const at = new Date(m.at)}
			{@const change = googleChange(m.id)}
			<div class="meeting">
				<p class="when">
					{day(at)}, {clockIn(at, zone)}{#if list?.person_time_zone && clockIn(at, list.person_time_zone) !== clockIn(at, zone)}{' '}({clockIn(at, list.person_time_zone)} their time){/if}{#if m.minutes}{' · '}{m.minutes} min{/if}{#if m.remarks}{' · '}{m.remarks}{/if}
					{#if m.meetUrl}· <a href={m.meetUrl} target="_blank" rel="noopener noreferrer">Meet link</a>{/if}
				</p>
				{#if m.id}
					<button type="button" class="btn text small" aria-expanded={open} onclick={() => (open = !open)} data-testid="meeting-details">Details</button>
				{/if}
				{#if m.id && m.mine && !m.unconfirmed && moving !== m.id}
					<button type="button" class="btn quiet icon" aria-label="Meeting options" title="Move, edit guests or cancel" aria-expanded={acting} onclick={() => (acting = !acting)} data-testid="meeting-options"><Icon path={MORE} /></button>
				{/if}
				{#if m.unconfirmed}
					<p class="unconfirmed" role="status" data-testid="meeting-not-confirmed">{NOT_CONFIRMED}</p>
				{/if}
				{#if m.id && m.mine && m.unconfirmed}
					{@const id = m.id}
					<div class="acts" data-testid="meeting-acts">
						<button type="button" class="btn quiet" onclick={() => bookAgain(m.at)} data-testid="meeting-book-again">Book again</button>
						<button type="button" class="btn quiet" onclick={() => cancel(id)} data-testid="meeting-cancel">Cancel meeting</button>
					</div>
				{:else if m.id && m.mine}
					{@const id = m.id}
					{#if moving === id}
						<form class="move" onsubmit={(e) => move(e, id)}>
							<span class="lbl" aria-hidden="true">Date</span>
							<DatePicker bind:value={date} label="New meeting day" min={repZone.today()} today={repZone.today()} testid="meeting-move-date" />
							<span class="lbl" aria-hidden="true">Time</span>
							<Select bind:value={time} options={timeOptions([time])} label="New meeting time" placeholder="Pick a time" testid="meeting-move-time" />
							<button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined}>Move</button>
							<button type="button" class="btn quiet" onclick={() => (moving = null)}>Keep the time</button>
						</form>
					{:else if acting}
						<div class="acts" data-testid="meeting-acts">
							<button type="button" class="btn quiet" onclick={() => startMove(id, m.at)} data-testid="meeting-move">Move</button>
							<button type="button" class="btn quiet" onclick={() => editGuests(id, m.guests, m.onMyCalendar)} data-testid="meeting-edit-guests">Edit guests</button>
							<button type="button" class="btn quiet" onclick={() => cancel(id)} data-testid="meeting-cancel">Cancel meeting</button>
						</div>
					{/if}
				{/if}
				{#if m.id && change}
					{@const id = m.id}
					<div class="google-change" role="status" data-testid="meeting-google-change">
						<p>{googleChangeText(change, zone)}</p>
						{#if m.mine}
							<div class="acts">
								{#if change.cancelled}
									<button type="button" class="btn quiet" aria-disabled={mutator.busy ? 'true' : undefined} onclick={() => markCancelled(id)} data-testid="meeting-google-mark-cancelled">Mark cancelled</button>
								{:else}
									<button type="button" class="btn quiet" aria-disabled={mutator.busy ? 'true' : undefined} onclick={() => useGoogleTime(id)} data-testid="meeting-google-take">Use the Google time</button>
									<button type="button" class="btn quiet" aria-disabled={mutator.busy ? 'true' : undefined} onclick={() => putBack(id, m.at, m.minutes)} data-testid="meeting-google-put-back">{putBackLabel(m.at, change, zone)}</button>
								{/if}
							</div>
						{/if}
					</div>
				{/if}
				{#if m.guests?.length}
					<p class="guests" hidden={!open} data-testid="meeting-guests-line">
						Invited: {m.guests.map((g) => guestText(g, m.onMyCalendar)).join(' · ')}
					</p>
				{/if}
				{#if m.id && m.reminders?.length}
					{@const id = m.id}
					<ul class="reminders" hidden={!open} aria-label="Reminders to the lead" data-testid="meeting-reminders">
						{#each m.reminders as r (r.id)}
							<li>
								<span>Reminder by {channelWord(r.channel)}: {day(new Date(r.at))}, {clockIn(new Date(r.at), zone)}</span>
								{#if canCancelReminders}
									<button type="button" class="btn text small" aria-label={`Cancel the ${channelWord(r.channel)} reminder, ${r.label}`} onclick={() => cancelReminder(id, r.id, channelWord(r.channel))} data-testid="reminder-cancel">Cancel</button>
								{/if}
							</li>
						{/each}
					</ul>
				{/if}
			</div>
		{/each}
		{#if booked.some((m) => m.id)}<p class="note" hidden={!open}>Check your calendar if this was changed there.</p>{/if}
		<FormMessage {message} />
	</section>
{/if}
<BookMeeting {personId} button={false} bind:open={bookAgainOpen} day={again.date} time={again.time} onbooked={() => load()} />
{#if editing.id}
	<EditGuests meetingId={editing.id} guests={editing.guests} mine={editing.mine} {list} bind:open={editOpen} onsaved={() => load()} />
{/if}

<style>
	.meetings {
		display: grid;
		gap: var(--space-2);
	}
	.meeting {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
	}
	.meeting p,
	.note {
		margin: 0;
	}
	.when {
		min-width: 0;
	}
	[hidden] {
		display: none !important;
	}
	.unconfirmed {
		flex: 1 1 100%;
		color: var(--warning);
		font-size: 0.875rem;
	}
	.google-change {
		flex: 1 1 100%;
		display: grid;
		gap: var(--space-2);
		color: var(--warning);
		font-size: 0.875rem;
	}
	.guests {
		flex: 1 1 100%;
		color: var(--text-2);
		font-size: 0.875rem;
		overflow-wrap: anywhere;
	}
	.note {
		color: var(--text-2);
		font-size: 0.875rem;
	}
	.reminders {
		flex: 1 1 100%;
		list-style: none;
		margin: 0;
		padding: 0;
		color: var(--text-2);
		font-size: 0.875rem;
	}
	.reminders li {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	/* Its two buttons together on a row of their own, under the line (round 7, 6.10: Move stood at the
	   line's end and Cancel meeting dropped to the next). */
	.acts {
		flex: 1 1 100%;
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.move {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	.lbl {
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
