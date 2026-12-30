<script lang="ts">
	/**
	 * What a status asks for beyond its name: the next action's day (and a time), the meeting's day
	 * and time, the reason it is not going ahead. The rules are the lead's page's own
	 * (`status-picker.ts`: `buildStatusBody`), so a cell and a bulk edit refuse exactly what the
	 * page refuses. Shared by the Status cell (in a dialog) and the bulk bar (in its panel).
	 */
	import { meetingTimeOptions, timeOptions, typedMeetingTime } from '$lib/admin/hours';
	import { api } from '$lib/api/client';
	import type { MeetingList } from '$lib/sales/google/types';
	import LeaveMeeting from '../LeaveMeeting.svelte';
	import OddHourAsk from '../OddHourAsk.svelte';
	import { comingBooking, leavesMeeting, oddMeetingAsk, type OddMeeting } from '../meeting-guards';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { repZone } from '$lib/sales/rep-zone';
	import { EMPTY_INPUT, MISSING_TEXT, bookedLine, buildStatusBody, followUpChips, meetingPrefill, saveCheck, type StatusInput } from '../status-picker';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { onMount, untrack } from 'svelte';
	import type { SetStatusBody, StatusDef } from '../types';
	import KeepNextAction from '../KeepNextAction.svelte';
	import { nextActionLine, withKeep } from '../next-action-line';
	import { wallClock } from '../status-picker';
	import NextActionFields from '../NextActionFields.svelte';
	import type { NextActionFields as NextFields } from '../next-action';

	let { def, from = '', lostReasons = [], today, submitLabel = 'Save', onsubmit, oncancel, person = null, waitingOptions = [], inDialog = false }: {
		/** In a dialog (the Status cell): the dialog's action row, stuck to the phone sheet's foot. */
		inDialog?: boolean;
		/** One lead (the cell): its next action is offered to keep or remove (CRM feedback, 14 Dec).
		 *  Leaving the meeting status with a booked meeting ahead asks Keep or Cancel. */
		person?: (NextFields & { id?: string; meeting_id?: string | null; meeting_at?: string | null; lane?: string; time_zone?: string | null }) | null;
		/** The studio's "Waiting for" list. */
		waitingOptions?: string[];
		def: StatusDef;
		/** The status the person is on now (leaving a meeting for a closed status needs a reason). */
		from?: string;
		lostReasons?: string[];
		today: string;
		submitLabel?: string;
		/** `cancel_meeting_id`: the meeting to cancel once the status is saved. */
		onsubmit: (body: SetStatusBody & { cancel_meeting_id?: string }) => void;
		oncancel: () => void;
	} = $props();
	const uid = $props.id();

	// A meeting status starts from the lead's meeting time (round 7, 1.2: it started empty).
	let input = $state<StatusInput>({ ...EMPTY_INPUT, ...(untrack(() => def.lane === 'meeting') ? meetingPrefill(untrack(() => person?.meeting_at), repZone.zone) : {}) });
	/** Booked on the calendar: the meeting row is read-only (moved on the meeting line). */
	const bookedAt = $derived(person?.meeting_id && person.meeting_at ? person.meeting_at : null);
	let missing = $state('');
	const chips = $derived(followUpChips(today));
	const times = $derived(timeOptions([input.followUpTime].filter(Boolean)));
	const meetingTimes = $derived(meetingTimeOptions([input.meetingTime].filter(Boolean)));

	// A table row doesn't say whether its meeting is booked: the lead's meetings do. Save waits.
	let booking = $state<{ id: string; at: string } | null>(null);
	let checking = $state(false);
	let meetingChoice = $state<'' | 'keep' | 'cancel'>('');
	onMount(() => {
		if (!person?.id || !leavesMeeting(person, def)) return;
		checking = true;
		void api(fetch, `/api/sales/meetings?person_id=${person.id}`)
			.then((r) => (r.ok ? (r.json() as Promise<MeetingList>) : null))
			.then((list) => (booking = comingBooking(list?.meetings ?? [], new Date())))
			.catch(() => {})
			.finally(() => (checking = false));
	});

	/** The odd-hour question on a meeting time: the instant asked about, and the one kept. */
	let askedAt = $state('');
	let keptAt = $state('');
	const oddNow = $derived(def.lane === 'meeting' && !bookedAt ? oddMeetingAsk(input.meetingDay, input.meetingTime, person?.time_zone, repZone.zone, new Date()) : null);
	const oddShown = $derived(oddNow && oddNow.at === askedAt ? oddNow : null);
	function useLater(ask: OddMeeting) {
		if (!ask.use) return;
		input.meetingTime = ask.use.time;
		keptAt = ask.use.at;
		void save();
	}
	function keepTime(ask: OddMeeting) {
		keptAt = ask.at;
		void save();
	}

	/** What saving does to the lead's next action: kept or cleared (the owner, 29 Dec). */
	const line = $derived(
		person
			? nextActionLine({
					lead: { ...person, status: from },
					def,
					how: 'table',
					today: leadDay(person.time_zone),
					choice: input.keepNext,
					meeting: { day: input.meetingDay, today, was: person.meeting_at ? wallClock(person.meeting_at, repZone.zone).day : '' }
				})
			: null
	);
	function leadDay(zone: string | null | undefined): string {
		try {
			return zone ? wallClock(new Date().toISOString(), zone).day : today;
		} catch {
			return today;
		}
	}

	function submit(e: Event) {
		e.preventDefault();
		void save();
	}
	async function save() {
		if (checking) return;
		if (booking && !meetingChoice) {
			missing = 'Keep or cancel the meeting.';
			return;
		}
		const built = buildStatusBody(def, input, from, repZone.zone);
		if (!built.ok) {
			missing = MISSING_TEXT[built.error];
			return;
		}
		missing = '';
		// An odd meeting hour is asked about in place; a past time is refused (round 7, 1.3).
		if (oddNow && (keptAt !== oddNow.at || !oddNow.keep)) {
			askedAt = oddNow.at;
			return;
		}
		const check = saveCheck(def, $state.snapshot(input), repZone.zone, new Date(), person?.time_zone, !!bookedAt);
		if (check.refuse) {
			missing = check.refuse;
			return;
		}
		if (check.ask && def.lane !== 'meeting' && !(await confirmAction({ title: 'Check the time', body: check.ask, confirmLabel: 'Save anyway', cancelLabel: 'Change' }))) return;
		onsubmit({ ...withKeep(built.body, line), ...(booking && meetingChoice === 'cancel' ? { cancel_meeting_id: booking.id } : {}) });
	}
</script>

<form class="form" onsubmit={submit} novalidate data-testid="status-form">
	{#if def.needs_follow_up}
		<div class="row" role="group" aria-label="Next action">
			<span class="label">Next action</span>
			<div class="line">
				{#each chips as c (c.label)}
					<button type="button" class="btn quiet choice" aria-pressed={input.followUpOn === c.date} onclick={() => (input.followUpOn = c.date)}>{c.label}</button>
				{/each}
				<DatePicker bind:value={input.followUpOn} label="Next action day" min={today} {today} placeholder="Pick" />
				<div class="time"><Select bind:value={input.followUpTime} label="Next action time" placeholder="Any time" options={times} /></div>
			</div>
		</div>
		<NextActionFields bind:action={input.action} bind:waitingFor={input.waitingFor} options={waitingOptions} />
	{/if}
	{#if def.lane === 'meeting'}
		<div class="row" role="group" aria-label="Meeting">
			<span class="label">Meeting</span>
			<div class="line">
				{#if bookedAt}
					<span class="booked" data-testid="status-form-booked-line">{bookedLine(bookedAt, repZone.zone)}</span>
				{:else}
					<DatePicker bind:value={input.meetingDay} label="Meeting day" min={today} {today} placeholder="Pick day" />
					<div class="time"><Select bind:value={input.meetingTime} label="Meeting time" placeholder="Time" options={meetingTimes} typed={typedMeetingTime} /></div>
				{/if}
				<input class="input" placeholder="Meeting notes" aria-label="Meeting notes (studio only)" aria-describedby="{uid}-remarks" bind:value={input.meetingRemarks} />
			</div>
			<!-- No invitation goes from here (the table, the bulk change): the words stay with the studio
			     (round 5, 8.3; round 3, priv no. 1 said the client read them, which was untrue here). -->
			<p class="hint" id="{uid}-remarks" data-testid="remarks-hint">Meeting notes (studio only): not sent to the client.</p>
		</div>
	{/if}
	{#if booking}<LeaveMeeting at={booking.at} zone={repZone.zone} bind:choice={meetingChoice} />{/if}
	{#if oddShown}<OddHourAsk ask={oddShown} onuse={() => useLater(oddShown)} onkeep={() => keepTime(oddShown)} />{/if}
	{#if missing}<p class="missing" role="alert">{missing}</p>{/if}
	{#if line}<KeepNextAction {line} bind:keep={input.keepNext} />{/if}
	<div class={inDialog ? 'ui-dialog__actions' : 'actions'}>
		<button type="button" class="btn quiet" onclick={oncancel}>Cancel</button>
		<button type="submit" class="btn" aria-disabled={checking ? 'true' : undefined} data-testid="status-form-save">{submitLabel}</button>
	</div>
</form>

<style>
	.form {
		display: grid;
		gap: var(--space-3);
	}
	.row {
		display: grid;
		gap: var(--space-1);
	}
	.label {
		font: var(--t-label);
		color: var(--text-2);
	}
	.line {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	.time {
		width: 9rem;
	}
	.booked {
		color: var(--text-strong);
	}
	.hint {
		margin: 0;
		font: var(--t-tiny);
		font-weight: 400;
		color: var(--text-2);
	}
	.missing {
		margin: 0;
		color: var(--danger);
	}
	.actions {
		display: flex;
		justify-content: flex-end;
		gap: var(--space-2);
	}
</style>
