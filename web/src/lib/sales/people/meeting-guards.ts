/** The guards on a meeting time saved without the booking window, on leaving a meeting status with
 *  an invitation out, and on a meeting time that was never booked. Pure, for the unit tests. */
import { oddHour, EARLIEST_UNASKED, LATEST_UNASKED } from '../google/book-meeting';
import { dayWords, instantAt, wallClock } from './status-picker';

/** Still to come at `now`. */
function ahead(at: string | null | undefined, now: Date): boolean {
	return !!at && new Date(at).getTime() > now.getTime();
}

/** A move out of the meeting lane. Discovery call done is the meeting held, so it never counts. */
export function leavesMeeting(lead: { lane?: string }, def: { lane: string; code?: string }): boolean {
	return lead.lane === 'meeting' && def.lane !== 'meeting' && def.code !== 'DC';
}

/** The rep must say Keep or Cancel: leaving the meeting lane with a booked meeting still ahead. */
export function needsCancelChoice(
	lead: { lane?: string; meeting_id?: string | null; meeting_at?: string | null },
	def: { lane: string; code?: string },
	now: Date
): boolean {
	return leavesMeeting(lead, def) && !!lead.meeting_id && ahead(lead.meeting_at, now);
}

/** The booked meeting still ahead in a lead's meetings (the table's rows don't carry it). */
export function comingBooking(
	meetings: { id: string; at: string; state: string; confirmed?: boolean }[],
	now: Date
): { id: string; at: string } | null {
	const m = meetings.find((x) => x.state === 'booked' && x.confirmed !== false && ahead(x.at, now));
	return m ? { id: m.id, at: m.at } : null;
}

/** A meeting status with a time still ahead and nothing booked: no invite, no reminders. */
export function notBooked(lead: { lane: string; meeting_at?: string | null; meeting_id?: string | null }, now: Date): boolean {
	return lead.lane === 'meeting' && !lead.meeting_id && ahead(lead.meeting_at, now);
}

/** "This lead has a meeting on Tue 12 Jan, 15:00 with a Google invite." on the rep's clock. */
export function bookedMeetingText(at: string, zone: string): string {
	const { day, time } = wallClock(at, zone);
	return `This lead has a meeting on ${dayWords(day)}, ${time} with a Google invite.`;
}

/** "02:00" → "2:00 AM". */
function twelve(time: string): string {
	const [h, m] = time.split(':').map(Number);
	return `${h % 12 || 12}:${String(m).padStart(2, '0')} ${h < 12 ? 'AM' : 'PM'}`;
}

export type OddMeeting = {
	/** The instant asked about. */
	at: string;
	question: string;
	/** The same day twelve hours later, for a small hour of the rep's ("02:00" for 2 pm). */
	use: { time: string; at: string; label: string } | null;
	/** "Keep 2:00 AM"; null when that time has passed (only `use` is left). */
	keep: string | null;
};

/** The question before a meeting time is saved without booking (the booking window asks its own),
 *  or null: `oddHour`'s rule, with the afternoon offered for an AM/PM slip. */
export function oddMeetingAsk(
	day: string,
	time: string,
	leadZone: string | null | undefined,
	repZone: string,
	now: Date
): OddMeeting | null {
	if (!day || !time) return null;
	const iso = instantAt(day, time, repZone);
	const odd = oddHour(new Date(iso), leadZone, repZone);
	if (!odd) return null;
	const [h, m] = time.split(':').map(Number);
	const mine = h * 60 + m;
	const repOdd = mine < EARLIEST_UNASKED || mine > LATEST_UNASKED;
	let use: OddMeeting['use'] = null;
	if (repOdd && h < 12) {
		const later = `${String(h + 12).padStart(2, '0')}:${time.slice(3, 5)}`;
		const at = instantAt(day, later, repZone);
		if (ahead(at, now)) use = { time: later, at, label: `Use ${twelve(later)}` };
	}
	const passed = !ahead(iso, now);
	// A time that has passed with no afternoon to offer is refused in its own words.
	if (passed && !use) return null;
	const what = repOdd ? odd.replace(/ Book anyway\?$/, '') : odd;
	return {
		at: iso,
		question: use ? `${what} Did you mean ${twelve(use.time)}?` : what,
		use,
		keep: passed ? null : `Keep ${twelve(time)}`
	};
}
