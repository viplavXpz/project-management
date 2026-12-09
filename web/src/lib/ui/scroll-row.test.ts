import { describe, expect, it } from 'vitest';
import { EDGE, hiddenEdges, scrollToShow } from './scroll-row';

// A tab row wider than a phone: 390 px of a 900 px row (QA I4).
describe('a row that scrolls sideways', () => {
	it('says which edges hide something', () => {
		expect(hiddenEdges(0, 390, 900)).toBe('end');
		expect(hiddenEdges(200, 390, 900)).toBe('both');
		expect(hiddenEdges(510, 390, 900)).toBe('start');
		// Rounded positions still count as the edge.
		expect(hiddenEdges(0.6, 390, 900)).toBe('end');
		expect(hiddenEdges(509.4, 390, 900)).toBe('start');
		expect(hiddenEdges(0, 390, 390)).toBe('');
	});

	it('brings the current item into view, clear of the fade, moving as little as it can', () => {
		// Settings at the far end: the row scrolls to its end.
		expect(scrollToShow(800, 100, 0, 390, 900)).toBe(510);
		// Numbers just past the right edge: enough to show it and the fade's room.
		expect(scrollToShow(350, 90, 0, 390, 900)).toBe(350 + 90 + EDGE - 390);
		// Today, back at the start.
		expect(scrollToShow(0, 80, 400, 390, 900)).toBe(0);
		// Already in view: no move.
		expect(scrollToShow(100, 80, 0, 390, 900)).toBe(0);
		// A row that fits never scrolls.
		expect(scrollToShow(300, 80, 0, 390, 390)).toBe(0);
	});
});
