import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { buildStatusBody, followUpChips } from './people/status-picker';
import { comesBackText } from './people/wrapup-form';
import { repZone, zoneFromToday, zonedToday } from './rep-zone';
import type { StatusDef } from './people/types';

// The rep's own day is in the rep's time zone (design §3, §8.8; review P10, C4), not India's.

const MS: StatusDef = { code: 'MS', label: 'Meeting scheduled', lane: 'meeting', needs_follow_up: false, quick_button: true, hidden: false, position: 5 } as StatusDef;
const input = { followUpOn: '', followUpTime: '', meetingDay: '2026-06-10', meetingTime: '15:00', meetingRemarks: '', reason: '' };

describe('the rep’s zone', () => {
	it('today_is_the_rep’s_own_day', () => {
		// 23:45 in London is already the next day in India.
		const late = new Date('2026-06-10T22:45:00Z');
		expect(zonedToday('Europe/London', late)).toBe('2026-06-10');
		expect(zonedToday('Asia/Kolkata', late)).toBe('2026-06-11');
		// "Tomorrow" from the rep's day, not two days away.
		expect(followUpChips(zonedToday('Europe/London', late))[0]).toEqual({ label: 'Tomorrow', date: '2026-06-11' });
	});

	it('a_meeting_time_is_read_on_the_rep’s_clock', () => {
		const b = buildStatusBody(MS, input, 'DC', 'Europe/London');
		expect(b.ok && b.body.meeting_at).toBe('2026-06-10T14:00:00.000Z');
		const dubai = buildStatusBody(MS, input, 'DC', 'Asia/Dubai');
		expect(dubai.ok && dubai.body.meeting_at).toBe('2026-06-10T11:00:00.000Z');
	});

	it('comes_back_names_the_rep’s_day', () => {
		// 10:00 on Monday in Honolulu is already Tuesday in India.
		expect(comesBackText({ next_try_at: '2026-06-15T20:00:00Z', parked: false }, 'Pacific/Honolulu')).toBe(
			'Comes back to your list on Monday morning.'
		);
	});

	it('the_zone_comes_from_today_and_a_bad_one_is_ignored', () => {
		expect(zoneFromToday({ time_zone: 'Europe/London' })).toBe('Europe/London');
		expect(zoneFromToday({ time_zone: 'Mars/Base' })).toBeNull();
		expect(zoneFromToday({})).toBeNull();
		repZone.set('Asia/Dubai');
		expect(repZone.zone).toBe('Asia/Dubai');
		repZone.set('Mars/Base');
		expect(repZone.zone).toBe('Asia/Dubai');
		expect(repZone.today(new Date('2026-06-10T20:30:00Z'))).toBe('2026-06-11');
	});

	it('the_sales_date_and_time_pickers_use_it_not_india', () => {
		const read = (p: string) => readFileSync(fileURLToPath(new URL(p, import.meta.url)), 'utf8');
		for (const f of ['people/StatusPicker.svelte', 'people/WrapUpCard.svelte', 'google/BookMeeting.svelte', 'google/MeetingLine.svelte']) {
			const text = read(f);
			expect(text, f).not.toMatch(/istToday|'Asia\/Kolkata'/);
			expect(text, f).toContain('repZone');
		}
	});
});
