/** The rules behind the status picker (design §6.2, §7.3, §9.4): which buttons, which dates, what
 *  is missing. Pure, so it runs in the unit tests; `OutcomeForm.svelte` draws it. */
import type { SetStatusBody, StatusDef } from './types';

/** `day` (YYYY-MM-DD) plus `n` calendar days. */
export function addDays(day: string, n: number): string {
	const [y, m, d] = day.split('-').map(Number);
	const t = new Date(Date.UTC(y, m - 1, d + n));
	return t.toISOString().slice(0, 10);
}

export interface Chip {
	label: string;
	date: string;
}

/** The follow-up shortcuts: Tomorrow, 3 days, Next week. ("Pick date" is the date picker.) */
export function followUpChips(today: string): Chip[] {
	return [
		{ label: 'Tomorrow', date: addDays(today, 1) },
		{ label: '3 days', date: addDays(today, 3) },
		{ label: 'Next week', date: addDays(today, 7) }
	];
}

const byPosition = (a: StatusDef, b: StatusDef) => a.position - b.position;

/** The buttons shown up front: the quick ones, not hidden, in list order. */
export function quickStatuses(defs: StatusDef[]): StatusDef[] {
	return defs.filter((d) => d.quick_button && !d.hidden).sort(byPosition);
}

/** What is under "More": everything else that is not hidden. */
export function moreStatuses(defs: StatusDef[]): StatusDef[] {
	return defs.filter((d) => !d.quick_button && !d.hidden).sort(byPosition);
}

/** Leaving a meeting or a discovery call for a closed status other than "company onboarded"
 *  needs a reason (the server's rule). */
export function reasonNeeded(from: string, to: StatusDef): boolean {
	return (from === 'MS' || from === 'DC') && to.lane === 'closed' && to.code !== 'CO';
}

/** The instant of `day` at `time` ("HH:MM") on the wall clock of `zone`, as an ISO string in UTC. */
export function instantAt(day: string, time: string, zone: string): string {
	const [y, m, d] = day.split('-').map(Number);
	const [hh, mm] = time.split(':').map(Number);
	const guess = Date.UTC(y, m - 1, d, hh, mm);
	const offsetMs = (at: number): number => {
		const f = new Intl.DateTimeFormat('en-GB', {
			timeZone: zone,
			year: 'numeric',
			month: 'numeric',
			day: 'numeric',
			hour: 'numeric',
			minute: 'numeric',
			second: 'numeric',
			hourCycle: 'h23'
		});
		const p = Object.fromEntries(f.formatToParts(new Date(at)).map((x) => [x.type, Number(x.value)]));
		return Date.UTC(p.year, p.month - 1, p.day, p.hour % 24, p.minute, p.second) - at;
	};
	const first = guess - offsetMs(guess);
	const second = guess - offsetMs(first);
	return new Date(second).toISOString();
}

export interface StatusInput {
	followUpOn: string;
	followUpTime: string;
	meetingDay: string;
	meetingTime: string;
	meetingRemarks: string;
	reason: string;
	/** The next action with the follow-up (CRM feedback, 14 Dec); Call when not set. */
	action?: 'call' | 'email' | 'whatsapp';
	waitingFor?: string;
	/** A status with no follow-up: keep or remove the lead's next action; null: the default. */
	keepNext?: boolean | null;
}

export const EMPTY_INPUT: StatusInput = {
	followUpOn: '',
	followUpTime: '',
	meetingDay: '',
	meetingTime: '',
	meetingRemarks: '',
	reason: '',
	action: 'call',
	waitingFor: '',
	keepNext: null
};

export type BuildError = 'follow_up_date_required' | 'meeting_time_required' | 'reason_required';

/** The request for choosing `def`, or what is missing: nothing is sent until it is complete. */
export function buildStatusBody(
	def: StatusDef,
	input: StatusInput,
	from: string,
	zone = 'Asia/Kolkata'
): { ok: true; body: SetStatusBody } | { ok: false; error: BuildError } {
	const body: SetStatusBody = { code: def.code };
	if (def.needs_follow_up) {
		if (!input.followUpOn) return { ok: false, error: 'follow_up_date_required' };
		body.follow_up_on = input.followUpOn;
		if (input.followUpTime) body.follow_up_time = `${input.followUpTime}:00`.slice(0, 8);
		body.follow_up_action = input.action ?? 'call';
		if (input.waitingFor?.trim()) body.waiting_for = input.waitingFor.trim();
	} else if (input.keepNext !== null && input.keepNext !== undefined) {
		// Sent only when the rep chose: the server's default keeps it (removes it on a close).
		body.keep_next_action = input.keepNext;
	}
	if (def.lane === 'meeting') {
		if (!input.meetingDay || !input.meetingTime) return { ok: false, error: 'meeting_time_required' };
		body.meeting_at = instantAt(input.meetingDay, input.meetingTime, zone);
		if (input.meetingRemarks.trim()) body.meeting_remarks = input.meetingRemarks.trim();
	}
	// No reason is asked for a close (owner's decision D3, 15 Dec): the closed status is the
	// reason, and the server records its name. One typed by an older screen is still sent.
	if (def.lane === 'closed' && input.reason.trim()) body.lost_reason = input.reason.trim();
	return { ok: true, body };
}

/** `at` (an instant) on the wall clock of `zone`: its day (`YYYY-MM-DD`) and time (`HH:MM`). */
export function wallClock(at: string, zone: string): { day: string; time: string } {
	const p = Object.fromEntries(
		new Intl.DateTimeFormat('en-CA', {
			timeZone: zone,
			year: 'numeric',
			month: '2-digit',
			day: '2-digit',
			hour: '2-digit',
			minute: '2-digit',
			hourCycle: 'h23'
		})
			.formatToParts(new Date(at))
			.map((x) => [x.type, x.value])
	);
	return { day: `${p.year}-${p.month}-${p.day}`, time: `${p.hour}:${p.minute}` };
}

/**
 * What the status picker shows after a meeting is booked from the wrap-up card (design §8.8: the
 * booking sets MS with the meeting's date and time): MS chosen (or the meeting status already
 * chosen, 17 Dec), the meeting's day and time on the rep's clock, the meeting remarks kept, any
 * follow-up the rep had picked dropped. Null when the studio has no meeting status.
 */
export function bookedMeeting(
	defs: StatusDef[],
	input: StatusInput,
	at: string,
	zone: string,
	current: StatusDef | null = null
): { def: StatusDef; input: StatusInput } | null {
	const def = (current?.lane === 'meeting' ? current : null) ?? defs.find((d) => d.code === 'MS') ?? defs.find((d) => d.lane === 'meeting');
	if (!def) return null;
	const { day, time } = wallClock(at, zone);
	return {
		def,
		input: { ...EMPTY_INPUT, meetingDay: day, meetingTime: time, meetingRemarks: input.meetingRemarks }
	};
}

/** The plain sentence for each thing that can be missing. */
export const MISSING_TEXT: Record<BuildError, string> = {
	follow_up_date_required: 'Pick the next action’s day.',
	meeting_time_required: 'Pick the day and time of the meeting.',
	reason_required: 'Say why it is not going ahead.'
};
