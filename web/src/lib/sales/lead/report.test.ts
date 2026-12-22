import { describe, expect, it } from 'vitest';
import { change, duration, ordinal, reportDate, reportText, share } from './report';

describe('the end-of-day report', () => {
	it('writes the lines as the reps send them, every status included', () => {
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
		expect(text).toBe('21st December 2026 Report:\nCalls Dialed : 35\nConnected Calls: 12\nCB: 6\nMB: 0\nNR: 17');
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
