import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { oddHour, shownMeetings } from './book-meeting';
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
		expect(shown).toEqual([{ id: null, at: '2026-12-12T09:30:00Z', minutes: null, meetUrl: null, mine: false, remarks: 'With the CMO' }]);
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

	it('asks outside 08:00 to 20:00 for the lead', () => {
		expect(oddHour(inIndia('03:00'), ist, ist)).toBe('3:00 am for the lead (IST): is that right?');
		expect(oddHour(inIndia('07:30'), ist, ist)).toContain('7:30 am');
		expect(oddHour(inIndia('20:30'), ist, ist)).toContain('8:30 pm');
		expect(oddHour(inIndia('00:00'), ist, ist)).toContain('12:00 am');
		for (const fine of ['08:00', '12:00', '15:00', '20:00']) expect(oddHour(inIndia(fine), ist, ist), fine).toBeNull();
	});

	it('goes by the lead’s clock, not the rep’s', () => {
		// 3 pm in India is 4:30 am in New York; 8 pm there is 6:30 am the next day in India.
		expect(oddHour(inIndia('15:00'), 'America/New_York', ist)).toContain('4:30 am for the lead');
		expect(oddHour(new Date('2026-12-30T01:00:00Z'), 'America/New_York', ist)).toBeNull();
	});

	it('uses the rep’s clock when the lead’s zone is unknown', () => {
		for (const unknown of [null, undefined, 'No/Where']) {
			expect(oddHour(inIndia('03:00'), unknown, ist)).toBe('3:00 am for you (IST): is that right?');
			expect(oddHour(inIndia('15:00'), unknown, ist)).toBeNull();
		}
	});
});
