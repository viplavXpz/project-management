import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { shownMeetings } from './book-meeting';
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
