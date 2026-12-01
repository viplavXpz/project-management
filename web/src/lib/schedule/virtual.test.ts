import { describe, expect, it } from 'vitest';
import {
	clipToDays,
	needsRefetch,
	prefixOffsets,
	visibleDays,
	visibleRows,
	wantedWindow
} from './virtual';

function range(a: number, b: number): number[] {
	return Array.from({ length: b - a + 1 }, (_, i) => a + i);
}

describe('rows', () => {
	const heights = Array.from({ length: 100 }, () => 40);
	const offsets = prefixOffsets(heights);

	it('prefix sums', () => {
		expect(prefixOffsets([10, 20, 30])).toEqual([0, 10, 30, 60]);
		expect(offsets[100]).toBe(4000);
	});

	it('shows the rows in view plus 6 of overscan on each side', () => {
		// Rows 25..34 are in view (1000..1400).
		expect(visibleRows(offsets, 1000, 400)).toEqual(range(19, 40));
		expect(visibleRows(offsets, 0, 400)).toEqual(range(0, 15));
		expect(visibleRows(offsets, 3800, 400)).toEqual(range(89, 99));
	});

	it('keeps the focused row rendered', () => {
		expect(visibleRows(offsets, 0, 400, 6, 80)).toEqual([...range(0, 15), 80]);
		expect(visibleRows(offsets, 0, 400, 6, 3)).toEqual(range(0, 15));
	});

	it('handles uneven heights', () => {
		const o = prefixOffsets([100, 10, 10, 10, 100, 100]);
		expect(visibleRows(o, 105, 15, 0)).toEqual([1, 2]);
		expect(visibleRows([0], 0, 400)).toEqual([]);
	});
});

describe('days', () => {
	it('visible day range for a scroll offset', () => {
		expect(visibleDays(0, 640, 64, 700)).toEqual({ first: 0, last: 9 });
		expect(visibleDays(6400, 640, 64, 700)).toEqual({ first: 100, last: 109 });
		expect(visibleDays(64 * 695, 640, 64, 700)).toEqual({ first: 695, last: 699 });
		expect(visibleDays(10, 640, 64, 700)).toEqual({ first: 0, last: 10 });
	});

	it('clips a bar to a day range', () => {
		expect(clipToDays(5, 20, 10, 30)).toEqual({ from: 10, to: 20 });
		expect(clipToDays(5, 8, 10, 30)).toBeNull();
		expect(clipToDays(12, 14, 10, 30)).toEqual({ from: 12, to: 14 });
		expect(clipToDays(25, 40, 10, 30)).toEqual({ from: 25, to: 30 });
	});
});

describe('the fetched window', () => {
	it('is the visible range plus one visible width on each side, at most 400 days', () => {
		expect(wantedWindow(100, 109)).toEqual({ from: 90, to: 119 });
		// 250 visible days: the margins shrink to fit 400.
		expect(wantedWindow(1000, 1249)).toEqual({ from: 925, to: 1324 });
		// Wider than 400: from the first visible day.
		expect(wantedWindow(0, 499)).toEqual({ from: 0, to: 399 });
	});

	it('refetches within a quarter width of an edge, never in a loop', () => {
		expect(needsRefetch(null, 100, 109)).toBe(true);
		const fetched = wantedWindow(100, 109);
		expect(needsRefetch(fetched, 100, 109)).toBe(false);
		expect(needsRefetch(fetched, 106, 115)).toBe(false);
		expect(needsRefetch(fetched, 108, 117)).toBe(true);
		expect(needsRefetch(fetched, 92, 101)).toBe(true);
		// Wider than 400 days: what was fetched for this view is enough.
		expect(needsRefetch(wantedWindow(0, 499), 0, 499)).toBe(false);
	});
});
