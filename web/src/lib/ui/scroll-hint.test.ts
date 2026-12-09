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
