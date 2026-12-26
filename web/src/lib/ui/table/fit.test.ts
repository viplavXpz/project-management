import { describe, expect, it } from 'vitest';
import { type FitColumn, HEAD_ROOM, fitWidths, headerMin } from './fit';

const c = (kind: string, width: number, minWidth: number, set = false): FitColumn => ({ kind, width, minWidth, set });

describe('fitWidths', () => {
	it('gives the spare to the text columns, Name counting double', () => {
		const w = fitWidths([c('text', 200, 100), c('text', 100, 80), c('number', 80, 60)], 700, 0);
		expect(w[2]).toBe(80);
		expect(w[0] - 200).toBeGreaterThan(w[1] - 100);
		expect(w[0] + w[1] + w[2]).toBeGreaterThanOrEqual(698);
	});
	it('leaves a width a person set alone when there is spare', () => {
		const w = fitWidths([c('text', 200, 100, true), c('text', 100, 80)], 600, 0);
		expect(w[0]).toBe(200);
		expect(w[1]).toBe(400);
	});
	it('gives the spare to the last unset column when no text column can take it, and nothing moves if all are set', () => {
		expect(fitWidths([c('number', 100, 50), c('number', 100, 50)], 400, 0)).toEqual([100, 300]);
		expect(fitWidths([c('text', 100, 50, true), c('text', 100, 50, true)], 400, 0)).toEqual([100, 100]);
	});
	it('shrinks unset columns toward their minimum before scrolling, and keeps set ones', () => {
		const w = fitWidths([c('text', 300, 100), c('text', 300, 100), c('text', 300, 100, true)], 800, 0);
		expect(w[2]).toBe(300);
		expect(w[0] + w[1]).toBeLessThanOrEqual(500);
		expect(w[0]).toBeGreaterThanOrEqual(100);
	});
	it('stops at the minimums and scrolls when they still do not fit', () => {
		expect(fitWidths([c('text', 300, 200), c('text', 300, 200)], 300, 0)).toEqual([200, 200]);
	});
	it('counts the fixed columns (tick, Open) out of the box', () => {
		expect(fitWidths([c('text', 100, 50)], 400, 116)).toEqual([284]);
	});
	it('gives the spare to the columns that grow, and shrinks them last', () => {
		const g = (width: number, min: number): FitColumn => ({ ...c('text', width, min), grow: true });
		const wide = fitWidths([g(200, 140), g(200, 140), c('text', 150, 110)], 700, 0);
		expect(wide[2]).toBe(150);
		expect(wide[0] - 200).toBeGreaterThan(wide[1] - 200);
		const tight = fitWidths([g(200, 140), g(200, 140), c('text', 150, 110)], 510, 0);
		expect(tight).toEqual([200, 200, 110]);
		const tighter = fitWidths([g(200, 140), g(200, 140), c('text', 150, 110)], 450, 0);
		expect(tighter[2]).toBe(110);
		expect(tighter[0] + tighter[1]).toBeLessThanOrEqual(340);
	});
	it('does nothing before the box is measured', () => {
		expect(fitWidths([c('text', 100, 50)], 0, 0)).toEqual([100]);
	});
});

describe('headerMin', () => {
	it('keeps every label whole on one line (round 3, ui no. 4: long headings wrapped)', () => {
		expect(headerMin('Company')).toBe(Math.ceil(7 * 7.5 + 40));
		expect(headerMin('Next action')).toBe(Math.ceil(11 * 7.5 + 40));
		expect(headerMin('Their time now')).toBe(Math.ceil(14 * 7.5 + 40));
	});
	it('uses the measured width when the table can measure it', () => {
		expect(headerMin('Job title', (t) => t.length * 6)).toBe(Math.ceil(9 * 6 + 40));
		expect(headerMin(' Rep ', (t) => (t === 'Rep' ? 24.2 : 0))).toBe(65);
	});
	it('is 40 px for an empty label: the menu gives way instead of holding 28 px (round 4, ui no. 1)', () => {
		expect(HEAD_ROOM).toBe(40);
		expect(headerMin('')).toBe(40);
		expect(headerMin('', () => 50)).toBe(40);
	});
});

describe('the manager’s seven columns at 1366 (round 4, ui no. 1)', () => {
	// The grid's box at 1366 x 768 beside the sidebar: 1050 px less its border and a 15 px
	// scrollbar, less the 44 px tick column. Widths and minimums as the Leads page gives them for
	// Name, Company, Job title (empty), Status (sized to "New lead"), Next action and Last note
	// (both empty) and Rep.
	const g = (width: number, min: number): FitColumn => ({ ...c('text', width, min), grow: true });
	const cols = (status: number): FitColumn[] => [
		g(200, 160),
		g(260, 160),
		c('text', headerMin('Job title'), headerMin('Job title')),
		c('choice', 230, status),
		c('date', headerMin('Next action'), headerMin('Next action')),
		c('text', headerMin('Last note'), headerMin('Last note')),
		c('choice', 160, 110)
	];
	it('fits with no sideways scroll, the empty columns and Status giving way first', () => {
		const w = fitWidths(cols(108), 1033, 44);
		expect(w.reduce((a, x) => a + x, 0)).toBeLessThanOrEqual(1033 - 44);
		expect(w[3]).toBe(108);
		expect(w[6]).toBe(110);
		// Unmeasured headings (7.5 px a letter) run wider than drawn ones: even so the name keeps
		// nearly all of its own 200 px.
		expect(w[0]).toBeGreaterThanOrEqual(190);
		expect(w[1]).toBeGreaterThanOrEqual(230);
	});
	it('with the longest status loaded, Name and Company still keep 160', () => {
		const w = fitWidths(cols(210), 1033, 44);
		expect(w.reduce((a, x) => a + x, 0)).toBeLessThanOrEqual(1033 - 44);
		expect(w[0]).toBeGreaterThanOrEqual(160);
		expect(w[1]).toBeGreaterThanOrEqual(160);
		expect(w[3]).toBe(210);
	});
});
