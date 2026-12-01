import { describe, expect, it } from 'vitest';
import { PALETTE, contrast, projectColour } from './colour';

describe('project colours', () => {
	it('has 12 entries', () => {
		expect(PALETTE).toHaveLength(12);
	});

	it('is stable for an id and spreads ids over the palette', () => {
		const id = '0193a7b2-1111-7000-8000-000000000001';
		expect(projectColour(id)).toEqual(projectColour(id));
		const used = new Set<number>();
		for (let n = 0; n < 200; n++) {
			used.add(PALETTE.indexOf(projectColour(`0193a7b2-0000-7000-8000-${String(n).padStart(12, '0')}`)));
		}
		expect(used.size).toBeGreaterThanOrEqual(10);
	});

	it('bar text meets 4.5:1 on every entry', () => {
		for (const entry of PALETTE) {
			expect(contrast(entry.text, entry.bg), `${entry.name}`).toBeGreaterThanOrEqual(4.5);
		}
	});

	it('computes WCAG contrast', () => {
		expect(contrast('#ffffff', '#000000')).toBeCloseTo(21, 0);
		expect(contrast('#777777', '#777777')).toBeCloseTo(1, 5);
	});
});
