/**
 * The meeting line's words for a meeting changed or cancelled in Google Calendar itself (30 Dec:
 * two meetings moved there from 2 AM to 2 PM still read 2 AM in the portal). The list reads the
 * event back and says what Google has (`google_change`); the rep takes Google's time, marks it
 * cancelled, or puts the portal's time back.
 */
import { dayAt } from '$lib/format';
import { clockIn } from './book-meeting';
import type { MeetingGoogleChange, MeetingList } from './types';

/** "Changed in Google: now Tue 5 Jan, 14:00 (60 min)." or "Cancelled in Google." */
export function googleChangeText(change: MeetingGoogleChange, zone: string, now: Date = new Date()): string {
	if (change.cancelled || !change.at) return 'Cancelled in Google.';
	const at = new Date(change.at);
	const length = change.minutes ? ` (${change.minutes} min)` : '';
	return `Changed in Google: now ${dayAt(at, zone, now)}, ${clockIn(at, zone)}${length}.`;
}

/** "Put back 02:00": the portal's own time, with its day when Google's is on another. */
export function putBackLabel(portalAt: string, change: MeetingGoogleChange, zone: string, now: Date = new Date()): string {
	const at = new Date(portalAt);
	const day = dayAt(at, zone, now);
	const sameDay = !!change.at && dayAt(new Date(change.at), zone, now) === day;
	return sameDay ? `Put back ${clockIn(at, zone)}` : `Put back ${day}, ${clockIn(at, zone)}`;
}

/** What "Use the Google time" and "Mark cancelled" say when the server refuses. */
export const FROM_GOOGLE_MESSAGES: Record<string, string> = {
	google_unchanged: 'Google and the portal have the same time now.',
	google_cancelled: 'This meeting was cancelled in Google, so its time cannot be used. Mark it cancelled instead.',
	google_not_cancelled: "This meeting is still on in Google, so it wasn't marked cancelled.",
	in_the_past: "Google's time has already passed. Log the outcome instead.",
	invalid_length: "Google's meeting is longer than the portal books (8 hours at most).",
	google_account_changed: "This meeting isn't on the Google calendar connected now (another Google account). Check the calendar it was booked on.",
	meeting_changed: 'This meeting was changed here meanwhile. Look at it again.'
};

/** How often the meeting line asks the server to read its meetings back from Google, at most
 *  (review, 30 Dec): a live update of the lead reloads the list without asking, unless a minute
 *  has passed. */
export const RECHECK_EVERY_MS = 60_000;

/** Whether this load asks for the read-back (`recheck=1`): always when asked outright (the page
 *  opened, a meeting changed here), else once a minute at most. */
export function shouldRecheck(asked: boolean, last: number | null, now: number): boolean {
	return asked || last === null || now - last >= RECHECK_EVERY_MS;
}

/** A list loaded without the read-back keeps what the last read-back found, for each meeting
 *  still booked at the same time and length. */
export function carryGoogleChanges(prev: MeetingList | null, next: MeetingList): MeetingList {
	if (!prev) return next;
	return {
		...next,
		meetings: next.meetings.map((m) => {
			const was = prev.meetings.find((p) => p.id === m.id);
			const keep = was?.google_change && m.state === 'booked' && was.at === m.at && was.minutes === m.minutes;
			return keep ? { ...m, google_change: was.google_change } : m;
		})
	};
}
