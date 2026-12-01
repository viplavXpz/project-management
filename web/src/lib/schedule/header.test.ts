import { describe, expect, it } from 'vitest';
import { dayNumber } from './dates';
import { monthSegments, monthText } from './header';

describe('month text fits its width (QA-3)', () => {
	it('gives the long name when there is room, then shorter, then nothing', () => {
		expect(monthText('2026-12-01', 200)).toBe('December 2026');
		expect(monthText('2026-12-01', 90)).toBe('Dec 2026');
		expect(monthText('2026-12-01', 40)).toBe('Dec');
		expect(monthText('2026-12-01', 20)).toBe('');
	});
});

describe('month segments never overlap (QA-3)', () => {
	const origin = dayNumber('2026-01-01');
	const dw = 4; // year zoom

	it('splits the visible days at each first of the month, clipped to what is visible', () => {
		// Visible: 25 Nov 2026 to 10 Jan 2027, as indexes from the canvas start.
		const first = dayNumber('2026-11-25') - origin;
		const last = dayNumber('2027-01-10') - origin;
		const segs = monthSegments(origin, first, last, dw);
		expect(segs.map((s) => s.day.slice(0, 7))).toEqual(['2026-11', '2026-12', '2027-01']);
		// The first month shows only its 6 visible days.
		expect(segs[0].days).toBe(6);
		expect(segs[1].days).toBe(31);
		expect(segs[2].days).toBe(10);
	});

	it('every segment ends where the next begins, so labels cannot print over each other', () => {
		for (const [from, to] of [
			['2026-11-25', '2027-03-01'],
			['2026-12-01', '2026-12-31'],
			['2026-12-31', '2027-01-01']
		]) {
			const first = dayNumber(from) - origin;
			const last = dayNumber(to) - origin;
			const segs = monthSegments(origin, first, last, dw);
			for (let i = 1; i < segs.length; i++) {
				expect(segs[i].index).toBe(segs[i - 1].index + segs[i - 1].days);
			}
			expect(segs.reduce((n, s) => n + s.days, 0)).toBe(last - first + 1);
			// Each label is cut to its own width.
			for (const s of segs) expect(s.text.length === 0 || s.text.length <= Math.ceil(s.days * dw / 5)).toBe(true);
		}
	});
});
