/**
 * Book meeting's rules: the default time, the date and time fields in a zone, the result view.
 * Kept free of Svelte so the unit tests run them.
 */
import { clockAt } from '$lib/format';
import type { MeetingList } from './types';

/** Working hours in the person's own time (design §7.1 default). */
export const DAY_START = 9 * 60;
export const DAY_END = 18 * 60;
export const LENGTHS = [30, 45, 60] as const;

type Parts = { y: number; m: number; d: number; h: number; min: number };

function zoneOrLocal(zone: string | null | undefined): string {
	if (zone) {
		try {
			new Intl.DateTimeFormat('en-GB', { timeZone: zone });
			return zone;
		} catch {
			// Unknown zone: fall back to the browser's.
		}
	}
	return Intl.DateTimeFormat().resolvedOptions().timeZone;
}

/** The wall-clock parts of `at` in `zone`. */
function partsIn(at: Date, zone: string): Parts {
	const f = new Intl.DateTimeFormat('en-GB', {
		timeZone: zone,
		year: 'numeric',
		month: '2-digit',
		day: '2-digit',
		hour: '2-digit',
		minute: '2-digit',
		hourCycle: 'h23'
	});
	const get = (type: string) => Number(f.formatToParts(at).find((p) => p.type === type)?.value ?? 0);
	return { y: get('year'), m: get('month'), d: get('day'), h: get('hour'), min: get('minute') };
}

/** Minutes `zone` is ahead of UTC at `at`. */
function offsetAt(at: Date, zone: string): number {
	const p = partsIn(at, zone);
	const asUtc = Date.UTC(p.y, p.m - 1, p.d, p.h, p.min);
	return Math.round((asUtc - Math.floor(at.getTime() / 60000) * 60000) / 60000);
}

function fromParts(p: Parts, zone: string): Date {
	const naive = Date.UTC(p.y, p.m - 1, p.d, p.h, p.min);
	const first = naive - offsetAt(new Date(naive), zone) * 60000;
	return new Date(naive - offsetAt(new Date(first), zone) * 60000);
}

const pad = (n: number) => String(n).padStart(2, '0');

/** The date and time fields for `at` in `zone` (`YYYY-MM-DD`, `HH:MM`). */
export function inputsFor(at: Date, zone?: string | null): { date: string; time: string } {
	const p = partsIn(at, zoneOrLocal(zone));
	return { date: `${p.y}-${pad(p.m)}-${pad(p.d)}`, time: `${pad(p.h)}:${pad(p.min)}` };
}

/** The instant of a date and time typed in `zone`; null when either is missing or invalid. */
export function instantOf(date: string, time: string, zone?: string | null): Date | null {
	const dm = /^(\d{4})-(\d{2})-(\d{2})$/.exec(date);
	const tm = /^(\d{2}):(\d{2})$/.exec(time);
	if (!dm || !tm) return null;
	return fromParts({ y: +dm[1], m: +dm[2], d: +dm[3], h: +tm[1], min: +tm[2] }, zoneOrLocal(zone));
}

/** The next half hour after `now` that is a weekday inside the person's working hours (in their
 *  zone), with room for a meeting of `minutes`. */
export function defaultStart(now: Date, personZone: string | null | undefined, minutes = 30): Date {
	const zone = zoneOrLocal(personZone);
	const p = partsIn(now, zone);
	let day = { y: p.y, m: p.m, d: p.d };
	let at = Math.floor((p.h * 60 + p.min) / 30) * 30 + 30;
	for (let i = 0; i < 14; i++) {
		const weekday = new Date(Date.UTC(day.y, day.m - 1, day.d)).getUTCDay();
		const weekend = weekday === 0 || weekday === 6;
		if (!weekend) {
			const start = Math.max(at, DAY_START);
			if (start + minutes <= DAY_END) {
				return fromParts({ ...day, h: Math.floor(start / 60), min: start % 60 }, zone);
			}
		}
		const next = new Date(Date.UTC(day.y, day.m - 1, day.d + 1));
		day = { y: next.getUTCFullYear(), m: next.getUTCMonth() + 1, d: next.getUTCDate() };
		at = DAY_START;
	}
	return new Date(now.getTime() + 30 * 60000);
}

/** Meetings start between these (minutes of the day) without a second question. */
export const EARLIEST_UNASKED = 8 * 60;
export const LATEST_UNASKED = 20 * 60;

/** The question to ask before booking a meeting at an odd hour for the lead (an AM/PM slip sends
 *  the invitation at once), or null. The hour is the lead's, or the rep's when the lead's zone is
 *  unknown. Never a refusal: leads abroad are real. */
export function oddHour(at: Date, leadZone: string | null | undefined, repZone: string | null | undefined): string | null {
	let lead: string | null = null;
	if (leadZone) {
		try {
			new Intl.DateTimeFormat('en-GB', { timeZone: leadZone });
			lead = leadZone;
		} catch {
			// Unknown zone: the rep's.
		}
	}
	const zone = lead ?? zoneOrLocal(repZone);
	const p = partsIn(at, zone);
	const minute = p.h * 60 + p.min;
	if (minute >= EARLIEST_UNASKED && minute <= LATEST_UNASKED) return null;
	// Twelve-hour with am/pm on purpose: it is the slip being caught.
	const time = `${p.h % 12 || 12}:${pad(p.min)} ${p.h < 12 ? 'am' : 'pm'}`;
	const name = new Intl.DateTimeFormat('en-IN', { timeZone: zone, timeZoneName: 'short' })
		.formatToParts(at)
		.find((part) => part.type === 'timeZoneName')?.value;
	return `${time} ${lead ? 'for the lead' : 'for you'}${name ? ` (${name})` : ''}: is that right?`;
}

/** The day and time already chosen for the meeting (the outcome form's, or the lead's Meeting
 *  scheduled), when both are given, valid and still ahead of `now` in `zone`; else null (the
 *  window then asks, starting from the default time). */
export function givenStart(day: string, time: string, zone: string | null | undefined, now: Date): { date: string; time: string } | null {
	const at = instantOf(day, time, zone);
	if (!at || at.getTime() <= now.getTime()) return null;
	return { date: day, time };
}

const DAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

/** "Thu 18 Dec at 15:00": a chosen day and time as one line. */
export function whenText(day: string, time: string): string {
	const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(day);
	if (!m) return time;
	const d = new Date(Date.UTC(+m[1], +m[2] - 1, +m[3]));
	return `${DAYS[d.getUTCDay()]} ${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]} at ${time}`;
}

/** Book meeting from the lead page starts from the meeting a status set (asked once, 17 Dec),
 *  never from one already booked: that one is moved from the meeting line (review, 17 Dec). */
export function meetingPreset(
	p: { lane: string; meeting_at?: string | null; meeting_id?: string | null },
	zone: string
): { day: string; time: string } {
	if (p.lane !== 'meeting' || !p.meeting_at || p.meeting_id) return { day: '', time: '' };
	const { date, time } = inputsFor(new Date(p.meeting_at), zone);
	return { day: date, time };
}

/** Book meeting is offered while the lead has no booked meeting coming (the server refuses a
 *  second one: `409 already_booked`). */
export function canBook(p: { meeting_id?: string | null }): boolean {
	return !p.meeting_id;
}

/** "15:30" in `zone` (the app's one 24-hour clock, review 2.2). */
export function clockIn(at: Date, zone?: string | null): string {
	return clockAt(at, zoneOrLocal(zone));
}

/** What the result view shows after booking. */
export function resultOf(m: { meet_url?: string | null; copy_text: string; at: string; [k: string]: unknown }): {
	meetUrl: string | null;
	copyText: string;
	at: string;
} {
	return { meetUrl: m.meet_url ?? null, copyText: m.copy_text, at: m.at };
}

/** `onbooked` at most once, whatever happens after (a double click, a second success). */
export function onceOnly<T>(fn: ((m: T) => void) | undefined): (m: T) => void {
	let done = false;
	return (m: T) => {
		if (done) return;
		done = true;
		fn?.(m);
	};
}

/** One line of the person page's meetings. `id` is null for a meeting set with the status only
 *  (no calendar event: nothing to move or cancel here). */
export type ShownMeeting = {
	id: string | null;
	at: string;
	minutes: number | null;
	meetUrl: string | null;
	mine: boolean;
	remarks: string | null;
	/** Reminders still to go (booked meetings only). */
	reminders?: MeetingList['meetings'][number]['reminders'];
};

/** The meetings the person page shows: the booked calendar meetings; else the meeting time set
 *  with the status (MS), when there is one. */
export function shownMeetings(
	list: MeetingList | null,
	fromStatus: { at: string; remarks?: string | null } | null
): ShownMeeting[] {
	const booked = (list?.meetings ?? [])
		.filter((m) => m.state === 'booked')
		.map((m) => ({ id: m.id, at: m.at, minutes: m.minutes, meetUrl: m.meet_url ?? null, mine: m.mine, remarks: null, ...(m.reminders?.length ? { reminders: m.reminders } : {}) }));
	if (booked.length > 0 || !fromStatus) return booked;
	return [{ id: null, at: fromStatus.at, minutes: null, meetUrl: null, mine: false, remarks: fromStatus.remarks ?? null }];
}

/** Book meeting's own sentences for Google's answers (CRM feedback, 14 Dec): a refusal says why,
 *  an outage says the meeting was not booked. */
export const GOOGLE_REFUSALS: Record<string, string> = {
	calendar_refused: 'Google Calendar refused to create the meeting. Ask an Admin to check that Google Calendar is switched on for the portal.',
	google_unavailable: 'Google Calendar did not answer. The meeting was not booked. Try again in a moment.',
	already_booked: 'This lead already has a meeting booked. Move it from the meeting line instead.'
};
