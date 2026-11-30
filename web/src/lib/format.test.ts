import { describe, expect, it } from 'vitest';
import { addYears, formatInstant, istToday } from './format';

describe('istToday', () => {
	it('reads the day in India whatever the machine zone is', () => {
		// 18:29 UTC is 23:59 IST the same day; 18:30 UTC is the next day in IST.
		expect(istToday(new Date('2026-11-30T18:29:00Z'))).toBe('2026-11-30');
		expect(istToday(new Date('2026-11-30T18:30:00Z'))).toBe('2026-12-01');
		expect(istToday(new Date('2026-12-31T20:00:00Z'))).toBe('2027-01-01');
	});
});

describe('formatInstant', () => {
	it('is en-GB in IST for every viewer', () => {
		expect(formatInstant('2026-11-30T11:07:00Z')).toBe('30 Nov 2026, 16:37');
		expect(formatInstant('2026-11-30T18:30:00Z')).toBe('1 Dec 2026, 00:00');
		expect(formatInstant(null)).toBe('');
		expect(formatInstant('not a date')).toBe('not a date');
	});
});

describe('addYears', () => {
	it('moves a day by whole years', () => {
		expect(addYears('2026-11-30', -1)).toBe('2025-11-30');
		expect(addYears('2028-02-29', -1)).toBe('2027-02-28');
	});
});
