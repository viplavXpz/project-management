import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { NOT_CONFIRMED, movedText, oddHour, shownMeetings } from './book-meeting';
import { FROM_GOOGLE_MESSAGES, RECHECK_EVERY_MS, carryGoogleChanges, googleChangeText, putBackLabel, shouldRecheck } from './meeting-line';
import type { Meeting } from './types';

// The person page shows the meetings with their Meet link, Move and Cancel, and Book meeting
// in its header (design §8.8; review P1).

const booked = (id: string, at: string, state = 'booked'): Meeting => ({
	id,
	person_id: 'p1',
	rep_id: 'r1',
	at,
	minutes: 30,
	meet_url: 'https://meet.google.com/abc',
	state,
	attendees: [],
	mine: true,
	rep_time_zone: 'Asia/Kolkata',
	copy_text: ''
});

describe('the meeting line', () => {
	it('shows_the_booked_calendar_meetings_only', () => {
		const list = { meetings: [booked('m1', '2026-12-12T09:30:00Z'), booked('m2', '2026-12-13T09:30:00Z', 'cancelled')], team: [] };
		expect(shownMeetings(list, { at: '2026-12-12T09:30:00Z', remarks: null }).map((m) => m.id)).toEqual(['m1']);
	});

	it('a_meeting_set_with_the_status_only_still_shows', () => {
		// MS chosen in the status picker: a time, no calendar event, nothing to move or cancel.
		const shown = shownMeetings({ meetings: [], team: [] }, { at: '2026-12-12T09:30:00Z', remarks: 'With the CMO' });
		expect(shown).toEqual([{ id: null, at: '2026-12-12T09:30:00Z', minutes: null, meetUrl: null, mine: false, onMyCalendar: false, remarks: 'With the CMO' }]);
		expect(shownMeetings(null, null)).toEqual([]);
	});

	it('the_person_page_has_book_meeting_in_its_menu_and_the_meeting_line', () => {
		const page = readFileSync(fileURLToPath(new URL('../../../routes/(app)/sales/people/[id]/+page.svelte', import.meta.url)), 'utf8');
		// "Book meeting" is an entry of the "…" menu, which opens the same window.
		expect(page).toContain("label: 'Book meeting'");
		expect(page).toContain('<BookMeeting');
		// The meeting line sits in the call brief beside the page (design D).
		const brief = readFileSync(fileURLToPath(new URL('../people/LeadBrief.svelte', import.meta.url)), 'utf8');
		expect(brief).toContain('<MeetingLine');
		expect(page).not.toContain('class="meeting"');
	});
});

describe('a meeting at an odd hour is asked about', () => {
	const ist = 'Asia/Kolkata';
	/** A clock time in India on 29 Dec. */
	const inIndia = (time: string) => new Date(`2026-12-29T${time}:00+05:30`);

	it('asks outside 08:00 to 20:00 on the rep’s clock first (23 Dec: 03:00 meant 3 pm)', () => {
		expect(oddHour(inIndia('03:00'), ist, ist)).toBe("That's 3:00 at night for you. Book anyway?");
		expect(oddHour(inIndia('07:30'), ist, ist)).toBe("That's 7:30 in the morning for you. Book anyway?");
		expect(oddHour(inIndia('20:30'), ist, ist)).toBe("That's 8:30 at night for you. Book anyway?");
		expect(oddHour(inIndia('00:00'), ist, ist)).toContain('12:00 at night');
		expect(oddHour(inIndia('03:00'), ist, ist, 'Move')).toBe("That's 3:00 at night for you. Move anyway?");
		for (const fine of ['08:00', '12:00', '15:00', '20:00']) expect(oddHour(inIndia(fine), ist, ist), fine).toBeNull();
	});

	it('then asks about the lead’s clock', () => {
		// 3 pm in India is 4:30 am in New York.
		expect(oddHour(inIndia('15:00'), 'America/New_York', ist)).toContain('4:30 am for the lead');
		// 8 pm in New York is 6:30 am the next day in India: the rep's own odd hour is asked.
		expect(oddHour(new Date('2026-12-30T01:00:00Z'), 'America/New_York', ist)).toBe("That's 6:30 in the morning for you. Book anyway?");
		// 11 am in New York is 9:30 pm in India: asked, for the rep.
		expect(oddHour(new Date('2026-12-29T16:00:00Z'), 'America/New_York', ist)).toContain('at night for you');
		// 10 am in Dubai is 11:30 in India: fine for both.
		expect(oddHour(new Date('2026-12-29T06:00:00Z'), 'Asia/Dubai', ist)).toBeNull();
	});

	it('uses the rep’s clock alone when the lead’s zone is unknown', () => {
		for (const unknown of [null, undefined, 'No/Where']) {
			expect(oddHour(inIndia('03:00'), unknown, ist)).toBe("That's 3:00 at night for you. Book anyway?");
			expect(oddHour(inIndia('15:00'), unknown, ist)).toBeNull();
		}
	});
});

describe('a booking Google never confirmed (round 3, 5.2)', () => {
	it('is marked, and a confirmed one is not', () => {
		const list = { meetings: [{ ...booked('m1', '2026-12-12T09:30:00Z'), meet_url: null, confirmed: false }, { ...booked('m2', '2026-12-13T09:30:00Z'), confirmed: true }], team: [] };
		expect(shownMeetings(list, null).map((m) => [m.id, m.unconfirmed ?? false])).toEqual([
			['m1', true],
			['m2', false]
		]);
	});

	it('offers the Book again it names (round 4, 5.6)', () => {
		expect(NOT_CONFIRMED).toBe("Google didn't confirm this booking. Book it again, or cancel it.");
		const line = readFileSync(fileURLToPath(new URL('./MeetingLine.svelte', import.meta.url)), 'utf8');
		const unconfirmed = line.slice(line.indexOf('m.mine && m.unconfirmed'), line.indexOf('{:else if m.id && m.mine}'));
		expect(unconfirmed).toContain('data-testid="meeting-book-again"');
		expect(unconfirmed).toContain('data-testid="meeting-cancel"');
		// The same window as Book meeting, at the booking's own time.
		expect(line).toMatch(/<BookMeeting \{personId\} button=\{false\} bind:open=\{bookAgainOpen\} day=\{again\.date\} time=\{again\.time\}/);
		expect(line).toContain('again = inputsFor(new Date(at), zone)');
	});

	it('the move toast says when nobody was told', () => {
		expect(movedText({ invitation_sent: true })).toBe('Meeting moved. Google sent the new time to everyone invited');
		expect(movedText({ invitation_sent: false })).toMatch(/nobody was told/);
		expect(movedText(null)).toBe('Meeting moved. Google sent the new time to everyone invited');
	});
});

describe('the meeting line shows who was invited (23 Dec)', () => {
	it('carries the guests of a booked meeting', () => {
		const m = { ...booked('m1', '2026-12-12T09:30:00Z'), guests: [{ name: 'Anita Rao', email: 'anita@brightleaf.example', role: 'client' }] };
		expect(shownMeetings({ meetings: [m], team: [] }, null)[0].guests).toEqual(m.guests);
		expect(shownMeetings({ meetings: [booked('m2', '2026-12-12T09:30:00Z')], team: [] }, null)[0].guests).toBeUndefined();
	});
});

describe('a meeting changed in Google Calendar itself (30 Dec)', () => {
	const ist = 'Asia/Kolkata';
	const now = new Date('2026-12-30T04:30:00Z');
	// Booked for 2:00 am on Tue 5 Jan, moved in Google to 2:00 pm the same day, an hour long.
	const portalAt = '2027-01-04T20:30:00Z';
	const moved = { cancelled: false, at: '2027-01-05T08:30:00Z', minutes: 60 };

	it('says what Google has now', () => {
		expect(googleChangeText(moved, ist, now)).toBe('Changed in Google: now Tue 5 Jan 2027, 14:00 (60 min).');
		expect(googleChangeText({ cancelled: true }, ist, now)).toBe('Cancelled in Google.');
	});

	it('names the portal time to put back, with its day when Google’s is another', () => {
		expect(putBackLabel(portalAt, moved, ist, now)).toBe('Put back 02:00');
		expect(putBackLabel(portalAt, { ...moved, at: '2027-01-06T08:30:00Z' }, ist, now)).toBe('Put back Tue 5 Jan 2027, 02:00');
	});

	it('explains each refusal of the server', () => {
		for (const code of ['google_unchanged', 'google_cancelled', 'google_not_cancelled', 'in_the_past', 'invalid_length', 'google_account_changed', 'meeting_changed']) expect(FROM_GOOGLE_MESSAGES[code], code).toBeTruthy();
	});

	it('shows the flag with its buttons on the meeting line', () => {
		const line = readFileSync(fileURLToPath(new URL('./MeetingLine.svelte', import.meta.url)), 'utf8');
		expect(line).toContain('data-testid="meeting-google-change"');
		expect(line).toContain('Use the Google time');
		expect(line).toContain('Mark cancelled');
		expect(line).toContain('/from-google');
	});
});

describe('the read-back is asked for sparingly (review, 30 Dec)', () => {
	it('asks when the page asks, else once a minute', () => {
		expect(shouldRecheck(true, 1_000, 1_000)).toBe(true);
		expect(shouldRecheck(false, null, 1_000)).toBe(true);
		expect(shouldRecheck(false, 1_000, 1_000 + RECHECK_EVERY_MS - 1)).toBe(false);
		expect(shouldRecheck(false, 1_000, 1_000 + RECHECK_EVERY_MS)).toBe(true);
	});

	it('keeps the last flag on a list loaded without it, while the meeting is unchanged', () => {
		const change = { cancelled: false, at: '2027-01-05T08:30:00Z', minutes: 60 };
		const prev = { meetings: [{ ...booked('m1', '2027-01-04T20:30:00Z'), google_change: change }, booked('m2', '2027-01-06T20:30:00Z')], team: [] };
		const next = { meetings: [booked('m1', '2027-01-04T20:30:00Z'), booked('m2', '2027-01-06T20:30:00Z')], team: [] };
		expect(carryGoogleChanges(prev, next).meetings.map((m) => m.google_change ?? null)).toEqual([change, null]);
		// Moved here, or cancelled: the old flag is dropped.
		const moved = { meetings: [booked('m1', '2027-01-05T08:30:00Z')], team: [] };
		expect(carryGoogleChanges(prev, moved).meetings[0].google_change).toBeUndefined();
		const gone = { meetings: [booked('m1', '2027-01-04T20:30:00Z', 'cancelled')], team: [] };
		expect(carryGoogleChanges(prev, gone).meetings[0].google_change).toBeUndefined();
		expect(carryGoogleChanges(null, next)).toBe(next);
	});

	it('only the meeting line asks for it', () => {
		const line = readFileSync(fileURLToPath(new URL('./MeetingLine.svelte', import.meta.url)), 'utf8');
		expect(line).toContain("'&recheck=1'");
		expect(line).toContain('load(false)');
	});
});
