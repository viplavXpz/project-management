import { describe, expect, it } from 'vitest';
import { daysText, parseCountries, repLine } from './repday';

describe('a rep day in words', () => {
	it('says a run of days as a range', () => {
		expect(daysText([1, 2, 3, 4, 5])).toBe('Mon to Fri');
		expect(daysText([6, 1, 2, 3, 4, 5])).toBe('Mon to Sat');
		expect(daysText([1, 3, 5])).toBe('Mon, Wed, Fri');
		expect(daysText([])).toBe('No working days');
	});

	it('reads countries typed by a person', () => {
		expect(parseCountries('in, ae  us;x')).toEqual(['IN', 'AE']);
		expect(parseCountries('')).toEqual([]);
	});

	it('sums up a rep', () => {
		expect(
			repLine({
				day: { target: 40, working_days: [1, 2, 3, 4, 5], time_zone: 'Asia/Dubai' },
				takes: { countries: ['AE'], segments: [], list_ids: [] }
			})
		).toBe('40 a day · Mon to Fri · Asia/Dubai · takes AE');
	});
});
