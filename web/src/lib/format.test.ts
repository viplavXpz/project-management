import { describe, expect, it } from 'vitest';
import { addYears, formatInstant, istToday, rowDay } from './format';

describe('istToday', () => {
	it('reads the day in India whatever the machine zone is', () => {
		// 18:29 UTC is 23:59 IST the same day; 18:30 UTC is the next day in IST.
		expect(istToday(new Date('2026-11-30T18:29:00Z'))).toBe('2026-11-30');
		expect(istToday(new Date('2026-11-30T18:30:00Z'))).toBe('2026-12-01');
		expect(istToday(new Date('2026-12-31T20:00:00Z'))).toBe('2027-01-01');
	});
});

describe('rowDay', () => {
	it('names the year only when it is not this one', () => {
		expect(rowDay('2026-12-22', '2026-12-02')).toBe('Tue 22 Dec');
		expect(rowDay('2027-01-05', '2026-12-02')).toBe('Tue 5 Jan 2027');
		expect(rowDay('')).toBe('');
	});
});

describe('formatInstant', () => {
	it('reads in IST, labelled, until the viewer zone is known', () => {
		expect(formatInstant('2026-11-30T11:07:00Z')).toBe('30 Nov 2026, 16:37 IST');
		expect(formatInstant('2026-11-30T18:30:00Z')).toBe('1 Dec 2026, 00:00 IST');
		// Chrome on Windows reports India by its old name.
		expect(formatInstant('2026-11-30T11:07:00Z', 'Asia/Calcutta')).toBe('30 Nov 2026, 16:37 IST');
		expect(formatInstant(null)).toBe('');
		expect(formatInstant('not a date')).toBe('not a date');
	});
	it('reads in the zone given, with its label', () => {
		expect(formatInstant('2026-12-02T22:25:00Z', 'America/Los_Angeles')).toBe('2 Dec 2026, 14:25 PST');
		expect(formatInstant('2026-12-02T22:25:00Z', 'UTC')).toBe('2 Dec 2026, 22:25 UTC');
		expect(formatInstant('2026-07-02T22:25:00Z', 'America/New_York')).toBe('2 Jul 2026, 18:25 EDT');
	});
});

describe('addYears', () => {
	it('moves a day by whole years', () => {
		expect(addYears('2026-11-30', -1)).toBe('2025-11-30');
		expect(addYears('2028-02-29', -1)).toBe('2027-02-28');
	});
});
