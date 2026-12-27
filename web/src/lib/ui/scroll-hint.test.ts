import { describe, expect, it } from 'vitest';
import { edges } from './scroll-hint';

describe('edges: which ends of a sideways row have more to see', () => {
	it('says nothing when everything fits', () => {
		expect(edges({ scrollLeft: 0, scrollWidth: 300, clientWidth: 300 })).toEqual({ left: false, right: false });
	});
	it('says there is more on the right at the start', () => {
		expect(edges({ scrollLeft: 0, scrollWidth: 420, clientWidth: 358 })).toEqual({ left: false, right: true });
	});
	it('says both in the middle and only the left at the end', () => {
		expect(edges({ scrollLeft: 30, scrollWidth: 420, clientWidth: 358 })).toEqual({ left: true, right: true });
		expect(edges({ scrollLeft: 62, scrollWidth: 420, clientWidth: 358 })).toEqual({ left: true, right: false });
	});
	it('ignores a pixel of rounding', () => {
		expect(edges({ scrollLeft: 61.5, scrollWidth: 420, clientWidth: 358 })).toEqual({ left: true, right: false });
	});
});

describe('centred', () => {
	it('keeps the first item of a row at the start', async () => {
		const { centred } = await import('./scroll-hint');
		expect(centred(0, 50, 190)).toBe(0);
	});
	it('puts a later item in the middle of the row', async () => {
		const { centred } = await import('./scroll-hint');
		expect(centred(300, 60, 200)).toBe(230);
	});
});

describe('a list that scrolls up and down (the sidebar menu)', async () => {
	const { edgesY, orphaned, place } = await import('./scroll-hint');
	it('says which ends have more', () => {
		expect(edgesY({ scrollTop: 0, scrollHeight: 500, clientHeight: 500 })).toEqual({ top: false, bottom: false });
		expect(edgesY({ scrollTop: 0, scrollHeight: 560, clientHeight: 500 })).toEqual({ top: false, bottom: true });
		expect(edgesY({ scrollTop: 60, scrollHeight: 560, clientHeight: 500 })).toEqual({ top: true, bottom: false });
	});
	it('tells an item in view from one cut off above or below', () => {
		const view = { top: 100, bottom: 600 };
		expect(place({ top: 120, bottom: 154 }, view)).toBe('in');
		expect(place({ top: 580, bottom: 614 }, view)).toBe('below');
		expect(place({ top: 80, bottom: 114 }, view)).toBe('above');
	});
	it('hides a heading shown at the cut edge without its first item', () => {
		const view = { top: 100, bottom: 600 };
		// "System" in view, Health cut off below it.
		expect(orphaned({ top: 570, bottom: 594 }, { top: 596, bottom: 630 }, view)).toBe(true);
		// Both in view: the heading shows.
		expect(orphaned({ top: 520, bottom: 544 }, { top: 546, bottom: 580 }, view)).toBe(false);
		// The heading itself is below the edge: nothing to hide.
		expect(orphaned({ top: 610, bottom: 634 }, { top: 636, bottom: 670 }, view)).toBe(false);
	});
});

describe('drawn: an item in a folded group is neither above nor below', async () => {
	const { drawn } = await import('./scroll-hint');
	it('an empty box (display: none) is not drawn', () => {
		expect(drawn({ width: 0, height: 0 })).toBe(false);
	});
	it('a row with a size is drawn', () => {
		expect(drawn({ width: 200, height: 34 })).toBe(true);
	});
});
