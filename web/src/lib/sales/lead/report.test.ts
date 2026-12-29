import { describe, expect, it } from 'vitest';
import { change, duration, ordinal, reportDate, reportText, share } from './report';

describe('the end-of-day report', () => {
	it('writes the lines as the reps send them, leaving out a status with 0', () => {
		const text = reportText({
			day: '2026-12-21',
			dials: 35,
			connected: 12,
			statuses: [
				{ code: 'CB', count: 6 },
				{ code: 'MB', count: 0 },
				{ code: 'NR', count: 17 }
			]
		});
		expect(text).toBe('21st December 2026 Report:\nCalls Dialed : 35\nConnected Calls: 12\nCB: 6\nNR: 17');
	});

	it('names the day with its ordinal', () => {
		expect([1, 2, 3, 4, 11, 12, 13, 21, 22, 23, 31].map(ordinal)).toEqual([
			'1st', '2nd', '3rd', '4th', '11th', '12th', '13th', '21st', '22nd', '23rd', '31st'
		]);
		expect(reportDate('2027-01-02')).toBe('2nd January 2027');
	});

	it('words the sums', () => {
		expect(share(12, 35)).toBe('34%');
		expect(share(0, 0)).toBe('–');
		expect([duration(45), duration(720), duration(3900)]).toEqual(['45 sec', '12 min', '1 h 05 min']);
		expect([change(5, 2), change(2, 5), change(4, 4)]).toEqual(['+3', '-3', 'same']);
	});
});

describe('the report to the letter', () => {
	it('gives every day of a month its ordinal', () => {
		const suffix = (n: number) => ordinal(n).slice(String(n).length);
		const st = [1, 21, 31];
		const nd = [2, 22];
		const rd = [3, 23];
		for (let n = 1; n <= 31; n++) {
			expect(suffix(n), String(n)).toBe(st.includes(n) ? 'st' : nd.includes(n) ? 'nd' : rd.includes(n) ? 'rd' : 'th');
		}
		expect([111, 112, 113, 101].map(ordinal)).toEqual(['111th', '112th', '113th', '101st']);
	});

	it('writes each month, without reading the date in the browser’s zone', () => {
		expect(Array.from({ length: 12 }, (_, m) => reportDate(`2027-${String(m + 1).padStart(2, '0')}-01`).split(' ')[1])).toEqual([
			'January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'
		]);
		expect(reportDate('2026-12-31')).toBe('31st December 2026');
	});

	it('keeps the dialled and connected lines on a day with no calls, and no status lines', () => {
		const text = reportText({ day: '2027-03-03', dials: 0, connected: 0, statuses: [{ code: 'DC_IRREL', count: 0 }] });
		expect(text).toBe('3rd March 2027 Report:\nCalls Dialed : 0\nConnected Calls: 0');
	});

	it('writes codes as the studio shows them', () => {
		const text = reportText({ day: '2027-03-03', dials: 1, connected: 1, statuses: [{ code: 'DC_IRREL', count: 1 }] });
		expect(text).toBe('3rd March 2027 Report:\nCalls Dialed : 1\nConnected Calls: 1\nDC_IRREL: 1');
	});

	it('rounds talk time and shares at their edges', () => {
		expect([duration(0), duration(59), duration(60), duration(3570), duration(3600)]).toEqual(['0 sec', '59 sec', '1 min', '1 h 00 min', '1 h 00 min']);
		expect([share(1, 3), share(2, 3), share(3, 3), share(0, 5)]).toEqual(['33%', '67%', '100%', '0%']);
	});
});

describe('emails sent in the report (29 Dec)', () => {
	const base = { day: '2027-03-03', dials: 1, connected: 1, statuses: [] };
	it('adds its own line, left out when none was sent', () => {
		expect(reportText({ ...base, emails_sent: 4 }).split('\n').at(-1)).toBe('Emails sent: 4');
		expect(reportText({ ...base, emails_sent: 0 })).not.toContain('Emails');
	});
});
