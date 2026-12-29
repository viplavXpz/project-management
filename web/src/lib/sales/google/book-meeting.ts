/**
 * Book meeting's rules: the default time, the date and time fields in a zone, the result view.
 * Kept free of Svelte so the unit tests run them.
 */
import { clockAt } from '$lib/format';
import type { MeetingList, TeamMember } from './types';
import { EMAIL_INVALID } from '../email-rule';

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

/** The question to ask before booking (or moving) a meeting at an odd hour, or null. The rep's
 *  own hour comes first (23 Dec: 03:00 typed for 3 pm, an AM/PM slip that sends the invitation at
 *  once); then the lead's, when their zone is known. Never a refusal: leads abroad are real. */
export function oddHour(
	at: Date,
	leadZone: string | null | undefined,
	repZone: string | null | undefined,
	verb: 'Book' | 'Move' = 'Book'
): string | null {
	const mine = partsIn(at, zoneOrLocal(repZone));
	const myMinute = mine.h * 60 + mine.min;
	if (myMinute < EARLIEST_UNASKED || myMinute > LATEST_UNASKED) {
		// Twelve-hour on purpose ("3:00 at night"): it is the slip being caught.
		const part = mine.h >= 5 && mine.h < 12 ? 'in the morning' : 'at night';
		return `That's ${mine.h % 12 || 12}:${pad(mine.min)} ${part} for you. ${verb} anyway?`;
	}
	let lead: string | null = null;
	if (leadZone) {
		try {
			new Intl.DateTimeFormat('en-GB', { timeZone: leadZone });
			lead = leadZone;
		} catch {
			// Unknown zone: the rep's hour was enough.
		}
	}
	if (!lead) return null;
	const p = partsIn(at, lead);
	const minute = p.h * 60 + p.min;
	if (minute >= EARLIEST_UNASKED && minute <= LATEST_UNASKED) return null;
	const time = `${p.h % 12 || 12}:${pad(p.min)} ${p.h < 12 ? 'am' : 'pm'}`;
	const name = new Intl.DateTimeFormat('en-IN', { timeZone: lead, timeZoneName: 'short' })
		.formatToParts(at)
		.find((part) => part.type === 'timeZoneName')?.value;
	return `${time} for the lead${name ? ` (${name})` : ''}: is that right?`;
}

/** An address the server takes (its `clean_email`): one `@`, a dot in the domain, no spaces or
 *  commas. */
export function emailOk(raw: string): boolean {
	const e = raw.trim();
	if (!e || e.length > 254 || /[\s,]/.test(e)) return false;
	const at = e.split('@');
	if (at.length !== 2) return false;
	const [local, domain] = at;
	return local.length > 0 && domain.includes('.') && !domain.startsWith('.') && !domain.endsWith('.');
}

/** One guest of a meeting, as the booking window and the meeting line show it. `guest` is an
 *  extra address the rep added (named by the address). */
export type Guest = { name: string; email?: string | null; role: 'client' | 'organizer' | 'team' | 'guest' | string; optedOut?: boolean };

/** At most this many extra guests on one meeting (the server's own limit). */
export const EXTRA_GUESTS_MAX = 20;

/** Who the invitation goes to, before booking: the organizer first ("You", or the rep whose
 *  calendar it goes on when `mine` is false), the client, the colleagues ticked (in the order they
 *  are listed), then the extra guests added; each with their address. */
export function guestsBefore(
	client: { name: string; email: string | null; optedOut?: boolean },
	team: TeamMember[],
	chosen: string[],
	extras: string[] = [],
	organizer: { name?: string; email?: string | null } | null = null,
	mine = true
): Guest[] {
	return [
		{ name: mine ? 'You' : (organizer?.name ?? 'The rep'), email: organizer?.email ?? null, role: 'organizer' },
		client.optedOut ? { name: client.name, email: null, role: 'client', optedOut: true } : { name: client.name, email: client.email, role: 'client' },
		...team.filter((m) => chosen.includes(m.id)).map((m) => ({ name: m.name, email: m.email ?? null, role: 'team' })),
		...extras.map((e) => ({ name: e, email: e, role: 'guest' }))
	];
}

/** A guest's words: "Anita Rao, anita@brightleaf.example", "you, organizer", "Rina",
 *  "cfo@brightleaf.example". The client's address is shown (it is where the invitation went);
 *  colleagues by name; an extra guest by their address. */
export function guestText(g: Guest, mine = true): string {
	if (g.role === 'organizer') return mine ? 'you, organizer' : `${g.name}, organizer`;
	if (g.role === 'client' && g.optedOut) return `${g.name}, opted out of email: not invited`;
	if (g.role === 'client') return g.email ? `${g.name}, ${g.email}` : `${g.name}, no email yet`;
	if (g.role === 'guest') return g.email ?? g.name;
	return g.name;
}

/** The first words of a guest's line in the booking window, the address going on its own muted
 *  line under them: "Anita Rao", "you, organizer", "Rina Rep"; an extra guest is their address
 *  alone (null: no second line). */
export function guestHead(g: Guest, mine = true): { head: string; mail: string | null } {
	if (g.role === 'client' && g.optedOut) return { head: guestText(g, mine), mail: null };
	if (g.role === 'client' && !g.email) return { head: guestText(g, mine), mail: null };
	if (g.role === 'guest') return { head: g.email ?? g.name, mail: null };
	const head = g.role === 'organizer' ? guestText(g, mine) : g.name;
	return { head, mail: g.email ?? null };
}

export const GUEST_ALREADY = 'Already invited.';
export const GUEST_IS_ORGANIZER = "That's the organizer's address: they're on the invite already.";
export const GUEST_LIMIT = `Up to ${EXTRA_GUESTS_MAX} extra guests can be invited.`;

/** An extra guest typed: checked as the server checks it, lower-cased, never the organizer or
 *  someone already invited, at most `EXTRA_GUESTS_MAX`. The list comes back unchanged with the
 *  reason when it is refused; a blank box is no change and no error. */
export function addGuest(
	extras: string[],
	raw: string,
	taken: { organizer?: string | null; invited: (string | null | undefined)[] }
): { extras: string[]; error: string | null } {
	const e = raw.trim().toLowerCase();
	if (!e) return { extras, error: null };
	if (!emailOk(e)) return { extras, error: EMAIL_INVALID };
	if (taken.organizer && taken.organizer.trim().toLowerCase() === e) return { extras, error: GUEST_IS_ORGANIZER };
	if (extras.includes(e) || taken.invited.some((a) => a?.trim().toLowerCase() === e)) return { extras, error: GUEST_ALREADY };
	if (extras.length >= EXTRA_GUESTS_MAX) return { extras, error: GUEST_LIMIT };
	return { extras: [...extras, e], error: null };
}

/** The list without this extra guest. */
export function removeGuest(extras: string[], email: string): string[] {
	return extras.filter((e) => e !== email.trim().toLowerCase());
}

/** What goes with a booking (or Edit guests) about the client's address: the one typed when none
 *  is on file; the correction, saved to the lead, when the rep changed it; else nothing. */
export function clientEmailBody(onFile: string | null, typed: string, changing: boolean): { email?: string; update_email?: true } {
	const t = typed.trim();
	if (!onFile) return t ? { email: t } : {};
	if (changing && t && t.toLowerCase() !== onFile.toLowerCase()) return { email: t, update_email: true };
	return {};
}

/** Edit guests starts from the meeting as it is: the colleagues on it (by their address) and the
 *  extra guests. */
export function guestsOnMeeting(guests: Guest[] | undefined, members: TeamMember[]): { team: string[]; extras: string[] } {
	const list = guests ?? [];
	const teamMail = list.filter((g) => g.role === 'team' && g.email).map((g) => g.email!.toLowerCase());
	return {
		team: members.filter((m) => m.email && teamMail.includes(m.email.toLowerCase())).map((m) => m.id),
		extras: list.filter((g) => g.role === 'guest' && g.email).map((g) => g.email!.toLowerCase())
	};
}

/** The toast after Edit guests: whether Google told everyone invited. */
export function guestsSavedText(m: { invitation_sent?: boolean | null } | null | undefined): string {
	return m?.invitation_sent === false
		? 'Guests not changed. The event was gone from your Google calendar, so nobody was told'
		: 'Guests saved. Google sent the invitation to everyone invited';
}

/** The server's refusals of the extra guests and the client's corrected address. */
export const GUEST_REFUSALS: Record<string, string> = {
	invalid_guest: "One of the guests' addresses isn't a full email address.",
	too_many_guests: GUEST_LIMIT
};

/** The note under the client's corrected address: it is saved to the lead. */
export const EMAIL_CORRECTION_HINT = "Saved as the lead's email, and noted on its history";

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
export function resultOf(m: { meet_url?: string | null; copy_text: string; at: string; guests?: Guest[]; on_my_calendar?: boolean; owner_not_connected?: string | null; [k: string]: unknown }): {
	meetUrl: string | null;
	copyText: string;
	at: string;
	guests: Guest[];
	mine: boolean;
	/** Why it is on the caller's calendar and not the lead's rep's. */
	note: string | null;
} {
	return {
		meetUrl: m.meet_url ?? null,
		copyText: m.copy_text,
		at: m.at,
		guests: m.guests ?? [],
		mine: m.on_my_calendar ?? true,
		note: m.owner_not_connected ? `Made on your calendar: ${m.owner_not_connected}'s Google isn't connected` : null
	};
}

/** The client's address the invitation went to (the first guest who is the client, else the
 *  first address sent to Google), so the outcome form knows the lead has an email now. */
export function invitedClient(m: { guests?: Guest[]; attendees?: string[] }): string | null {
	const client = m.guests?.find((g) => g.role === 'client' && g.email);
	return client?.email ?? m.attendees?.[0] ?? null;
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
	/** On the caller's own calendar. */
	onMyCalendar: boolean;
	remarks: string | null;
	/** Reminders still to go (booked meetings only). */
	reminders?: MeetingList['meetings'][number]['reminders'];
	/** Who was invited (booked meetings only). */
	guests?: Guest[];
	/** Google never confirmed this booking (round 3, 5.2): Book again, or cancel it. */
	unconfirmed?: boolean;
};

/** What the meeting line says under a booking Google never confirmed; its Book again and Cancel
 *  meeting buttons sit beside it (round 4, 5.6: the line named a button it did not draw). */
export const NOT_CONFIRMED = "Google didn't confirm this booking. Book it again, or cancel it.";

/** The toast after a move: whether Google told everyone invited (round 3, 5.2). */
export function movedText(m: { invitation_sent?: boolean | null } | null | undefined): string {
	return m?.invitation_sent === false
		? 'Meeting moved here only. The event was gone from your Google calendar, so nobody was told'
		: 'Meeting moved. Google sent the new time to everyone invited';
}

/** The meetings the person page shows: the booked calendar meetings; else the meeting time set
 *  with the status (MS), when there is one. */
export function shownMeetings(
	list: MeetingList | null,
	fromStatus: { at: string; remarks?: string | null } | null
): ShownMeeting[] {
	const booked = (list?.meetings ?? [])
		.filter((m) => m.state === 'booked')
		.map((m) => ({ id: m.id, at: m.at, minutes: m.minutes, meetUrl: m.meet_url ?? null, mine: m.mine, onMyCalendar: m.on_my_calendar ?? m.mine, remarks: null, ...(m.reminders?.length ? { reminders: m.reminders } : {}), ...(m.guests?.length ? { guests: m.guests } : {}), ...(m.confirmed === false ? { unconfirmed: true } : {}) }));
	if (booked.length > 0 || !fromStatus) return booked;
	return [{ id: null, at: fromStatus.at, minutes: null, meetUrl: null, mine: false, onMyCalendar: false, remarks: fromStatus.remarks ?? null }];
}

/** A meeting on another rep's calendar, whose Google can't be used now. */
export const CALENDAR_NOT_CONNECTED = "The Google account holding this meeting isn't connected. Ask that rep to connect it in Settings.";

/** Book meeting's own sentences for Google's answers (CRM feedback, 14 Dec): a refusal says why,
 *  an outage says the meeting was not booked. */
export const GOOGLE_REFUSALS: Record<string, string> = {
	calendar_not_connected: CALENDAR_NOT_CONNECTED,
	calendar_refused: 'Google Calendar refused to create the meeting. Ask an Admin to check that Google Calendar is switched on for the portal.',
	// Round 4 (5.3): Book again with the same time sends no second invitation, and nothing at all
	// while the first press is still on its way.
	google_unavailable: "Google didn't answer, so the booking isn't confirmed. Press Book again with the same time; the client won't get a second invitation.",
	// Round 4 (5.5): a rate limit, not a switched-off Calendar. Nothing was booked.
	calendar_busy: 'Google Calendar is busy right now, so nothing was booked. Try again in a few minutes.',
	// Round 5 (3.8): the portal's daily Calendar limit, which a few minutes will not fix.
	calendar_limit: "Google's daily calendar limit is reached, so nothing was booked. Try again tomorrow or ask the sales manager.",
	// Round 6 (3.4): this rep's own Google account hit Calendar's usage limits; other reps can book.
	calendar_account_limit:
		"Your Google account hit Google Calendar's usage limits (often too many invitations to outside guests), so nothing was booked. It lifts by itself within a day; a colleague can book this one meanwhile.",
	request_in_progress: 'A booking for this lead is on its way. Wait a moment.',
	already_booked: 'This lead already has a meeting booked. Move it from the meeting line instead.',
	invalid_remarks: 'Keep the note for the invitation to 1,000 characters.'
};

/** The label of Book meeting's box for the invitation's note (round 4, 5.1): only what is typed
 *  here goes to the client; the lead's own meeting remarks never do. */
export const INVITATION_NOTE = "Remarks · goes on the client's invitation";

/** Book meeting's sentences about the client's email (23 Dec: no booking without the client). */
export const EMAIL_NEEDED = 'The invite goes to the client, so their email is needed.';
/** Said before Book when the lead opted out of email (or asked not to be contacted). */
export const OPTED_OUT = "This client opted out of email, so an invite can't be sent.";
export const EMAIL_REFUSALS: Record<string, string> = {
	no_email: EMAIL_NEEDED,
	invalid_email: EMAIL_INVALID,
	has_email: 'This lead has another email on file now. It is shown in the guests; check it and try again.',
	client_must_be_invited: 'The client is always invited to the meeting.',
	opted_out: OPTED_OUT
};
