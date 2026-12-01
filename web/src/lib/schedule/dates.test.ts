import { afterAll, describe, expect, it } from 'vitest';
import {
	addDays,
	dayFromNumber,
	dayNumber,
	daysBetween,
	formatDay,
	formatRange,
	isoWeekday,
	weekStart,
	workingDays,
	monthStart,
	rangeLabel
} from './dates';

// D9: every date is an IST calendar day as `YYYY-MM-DD`; the maths must not depend on the
// browser's zone. Run the whole suite under three zones, including one west of UTC and one
// whose day starts before IST's.
const ZONES = ['America/Los_Angeles', 'Asia/Kolkata', 'Pacific/Auckland'];
const original = process.env.TZ;
afterAll(() => {
	process.env.TZ = original;
});

for (const zone of ZONES) {
	describe(`dates under TZ=${zone}`, () => {
		it('day numbers round-trip', () => {
			process.env.TZ = zone;
			expect(dayNumber('1970-01-01')).toBe(0);
			expect(dayNumber('2026-12-01')).toBe(20788);
			expect(dayFromNumber(20788)).toBe('2026-12-01');
			for (const d of ['2024-02-29', '2026-03-29', '2026-10-25', '2026-12-31', '2027-01-01']) {
				expect(dayFromNumber(dayNumber(d))).toBe(d);
			}
		});

		it('adds days across month ends and the clocks changing elsewhere', () => {
			process.env.TZ = zone;
			expect(addDays('2026-11-30', 1)).toBe('2026-12-01');
			expect(addDays('2026-03-28', 2)).toBe('2026-03-30');
			expect(addDays('2026-01-01', -1)).toBe('2025-12-31');
			expect(daysBetween('2026-12-01', '2026-12-08')).toBe(7);
		});

		it('weeks start on Monday', () => {
			process.env.TZ = zone;
			expect(isoWeekday('2026-12-06')).toBe(7); // Sunday
			expect(isoWeekday('2026-12-07')).toBe(1);
			expect(weekStart('2026-12-06')).toBe('2026-11-30');
			expect(weekStart('2026-11-30')).toBe('2026-11-30');
			expect(monthStart('2026-12-17')).toBe('2026-12-01');
		});

		it('formats IST strings without the local zone', () => {
			process.env.TZ = zone;
			expect(formatDay('2026-12-03')).toBe('3 Dec');
			expect(formatRange('2026-12-03', '2026-12-07')).toBe('3–7 Dec');
			expect(formatRange('2026-11-30', '2026-12-02')).toBe('30 Nov – 2 Dec');
			expect(formatRange('2026-12-03', '2026-12-03')).toBe('3 Dec');
			expect(rangeLabel('2026-12-03', '2026-12-07')).toBe('3 to 7 December');
			expect(rangeLabel('2026-11-30', '2026-12-02')).toBe('30 November to 2 December');
		});

		it('counts working days with the studio calendar', () => {
			process.env.TZ = zone;
			const monFri = [1, 2, 3, 4, 5];
			expect(workingDays('2026-11-30', '2026-12-06', monFri, [])).toBe(5);
			expect(workingDays('2026-11-30', '2026-12-06', monFri, ['2026-12-02'])).toBe(4);
			expect(workingDays('2026-12-05', '2026-12-06', monFri, [])).toBe(0);
		});
	});
}
