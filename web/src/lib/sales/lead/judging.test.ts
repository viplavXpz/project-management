import { describe, expect, it } from 'vitest';
import { countChange, months, niceMax, oldMonthTitle, perDayParts, periodOf, periodRange, rateChange, rateParts, repDashboardQuery, reportQuery } from './judging';

// A Wednesday.
const today = '2026-12-30';
const r = (num: number, den: number) => ({ num, den, rate: den ? num / den : null });

describe('the periods', () => {
	it('are weeks from Monday and calendar months', () => {
		expect(periodRange('week', today)).toEqual({ from: '2026-12-28', to: today });
		expect(periodRange('last-week', today)).toEqual({ from: '2026-12-21', to: '2026-12-27' });
		expect(periodRange('month', today)).toEqual({ from: '2026-12-01', to: today });
		expect(periodRange('last-month', today)).toEqual({ from: '2026-11-01', to: '2026-11-30' });
		expect(periodRange('2026-02', today)).toEqual({ from: '2026-02-01', to: '2026-02-28' });
		expect(periodRange('custom', today)).toBeNull();
		expect(periodRange('last-month', '2027-01-05')).toEqual({ from: '2026-12-01', to: '2026-12-31' });
	});

	it('go back to February 2026', () => {
		expect(months(today)[0]).toBe('2026-12');
		expect(months(today).at(-1)).toBe('2026-02');
		expect(months('2027-01-02').slice(0, 2)).toEqual(['2027-01', '2026-12']);
	});

	it('name the days in the address', () => {
		expect(periodOf('2026-12-28', today, today)).toBe('week');
		expect(periodOf('2026-09-01', '2026-09-30', today)).toBe('2026-09');
		expect(periodOf('2026-12-01', '2026-12-10', today)).toBe('custom');
	});

	it('give the rep dashboard the same days', () => {
		expect(repDashboardQuery('2026-12-28', today, today).query.toString()).toBe('period=week');
		expect(repDashboardQuery('2026-11-01', '2026-11-30', today)).toMatchObject({ period: 'custom' });
		expect(reportQuery({ from: 'a', to: 'b', market: 'india' })).toBe('from=a&to=b&market=india');
	});
});

describe('rates', () => {
	it('show counts under 20 and a percentage with its counts from 20', () => {
		expect(rateParts(r(3, 4))).toEqual({ main: '3 of 4', sub: '' });
		expect(rateParts(r(19, 19))).toEqual({ main: '19 of 19', sub: '' });
		expect(rateParts(r(15, 20))).toEqual({ main: '75%', sub: '15 of 20' });
		expect(rateParts(r(0, 0))).toEqual({ main: '–', sub: '' });
	});

	it('divide a count by working days', () => {
		expect(perDayParts({ count: 65, days: 2 }, 50)).toEqual({ main: '32.5 / 50', sub: '65 in 2 days' });
		expect(perDayParts({ count: 0, days: 0 })).toEqual({ main: '–', sub: '' });
	});
});

describe('the change from before', () => {
	it('says the difference and what it was', () => {
		expect(countChange(8, 5)).toBe('+3 (was 5)');
		expect(countChange(2, 5)).toBe('-3 (was 5)');
		expect(countChange(5, 5)).toBe('Same as before');
	});

	it('gives points only when both rates have 20 or more', () => {
		expect(rateChange(r(16, 20), r(14, 20))).toBe('+10 points (was 70%)');
		expect(rateChange(r(3, 4), r(14, 20))).toBe('Was 70%');
		expect(rateChange(r(16, 20), r(3, 4))).toBe('Was 3 of 4');
		expect(rateChange(r(1, 2), r(0, 0))).toBe('Nothing to compare with');
	});
});

describe('the rest', () => {
	it('titles a month, with its days when cut', () => {
		expect(oldMonthTitle({ label: '2026-11', from: '2026-11-01', to: '2026-11-30' })).toBe('November 2026');
		expect(oldMonthTitle({ label: '2026-12', from: '2026-12-01', to: '2026-12-13' })).toBe('December 2026 (1 Dec to 13 Dec)');
	});

	it('rounds the top of the chart', () => {
		expect([niceMax(0), niceMax(7), niceMax(34), niceMax(120)]).toEqual([4, 10, 50, 200]);
	});
});
