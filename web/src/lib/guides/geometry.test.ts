import { describe, expect, it } from 'vitest';
import { MARGIN, NOTE_H, NOTE_W, cutout } from './geometry';

const desktop = { w: 1440, h: 900 };
const phone = { w: 375, h: 812 };
const box = (x: number, y: number, w: number, h: number) => ({ left: x, top: y, width: w, height: h });

describe('cutout', () => {
	it('below_when_it_fits', () => {
		const c = cutout(box(200, 100, 120, 40), desktop);
		expect(c.note.side).toBe('below');
		expect(c.hole).toEqual({ x: 192, y: 92, w: 136, h: 56 });
		expect(c.note.y).toBeGreaterThan(c.hole.y + c.hole.h);
		// The arrow goes up from the note's top edge to the hole's bottom edge.
		expect(c.arrow.from.y).toBe(c.note.y);
		expect(c.arrow.to.y).toBe(c.hole.y + c.hole.h);
	});

	it('above_near_the_bottom', () => {
		const c = cutout(box(600, 820, 120, 40), desktop);
		expect(c.note.side).toBe('above');
		expect(c.note.y + NOTE_H).toBeLessThan(c.hole.y);
		expect(c.note.y).toBeGreaterThanOrEqual(MARGIN);
		expect(c.arrow.to.y).toBe(c.hole.y);
	});

	it('to_the_side_when_neither_above_nor_below_fits', () => {
		// A tall target on a short screen: no room above or below.
		const c = cutout(box(100, 120, 200, 300), { w: 1440, h: 500 });
		expect(c.note.side).toBe('right');
		expect(c.note.x).toBeGreaterThan(c.hole.x + c.hole.w);
		expect(c.note.y).toBeGreaterThanOrEqual(MARGIN);
		expect(c.note.y + NOTE_H).toBeLessThanOrEqual(500 - MARGIN);
	});

	it('never_outside_the_viewport', () => {
		const c = cutout(box(1430, 100, 10, 30), desktop);
		expect(c.note.w).toBe(NOTE_W);
		expect(c.note.x + c.note.w).toBeLessThanOrEqual(1424);
		expect(c.note.x).toBeGreaterThanOrEqual(MARGIN);
		// And at the left edge too.
		const left = cutout(box(0, 100, 10, 30), desktop);
		expect(left.note.x).toBeGreaterThanOrEqual(16);
		// Every corner, for a target anywhere.
		for (const [x, y] of [[0, 0], [1430, 0], [0, 890], [1430, 890], [700, 450]]) {
			const n = cutout(box(x, y, 10, 10), desktop).note;
			expect(n.x).toBeGreaterThanOrEqual(MARGIN);
			expect(n.y).toBeGreaterThanOrEqual(MARGIN);
			expect(n.x + n.w).toBeLessThanOrEqual(desktop.w - MARGIN);
			expect(n.y + NOTE_H).toBeLessThanOrEqual(desktop.h - MARGIN);
		}
	});

	it('phone_note_is_a_bottom_sheet', () => {
		const c = cutout(box(40, 120, 100, 44), phone);
		expect(c.note).toEqual({ x: 16, y: 812 - 16 - NOTE_H, w: 375 - 32, side: 'below' });
		// The arrow points up to the target.
		expect(c.arrow.from.y).toBe(c.note.y);
		expect(c.arrow.to.y).toBe(c.hole.y + c.hole.h);
		expect(c.arrow.to.y).toBeLessThan(c.arrow.from.y);
	});

	it('phone_sheet_moves_to_the_top_when_it_would_cover_the_target', () => {
		// A bar fixed to the bottom of the screen cannot scroll out of the sheet's way.
		const c = cutout(box(40, 740, 140, 44), phone);
		expect(c.note).toEqual({ x: 16, y: 16, w: 375 - 32, side: 'above' });
		expect(c.arrow.from.y).toBe(16 + NOTE_H);
		expect(c.arrow.to.y).toBe(c.hole.y);
		expect(c.arrow.from.y).toBeLessThan(c.arrow.to.y);
		// A target that fills the screen leaves the sheet at the bottom.
		expect(cutout(box(0, 0, 375, 812), phone).note.side).toBe('below');
	});

	it('uses_the_measured_note_size', () => {
		// The default height does not fit below; the measured (shorter) note does.
		expect(cutout(box(600, 680, 120, 40), desktop).note.side).toBe('above');
		const c = cutout(box(600, 680, 120, 40), desktop, 8, { w: NOTE_W, h: 120 });
		expect(c.note.side).toBe('below');
	});
});
