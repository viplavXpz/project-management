import { describe, expect, it } from 'vitest';
import { type FitColumn, fitWidths, headerMin } from './fit';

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
	it('keeps a short label whole on its one line', () => {
		expect(headerMin('Company')).toBe(Math.ceil(7 * 7.5 + 68));
		expect(headerMin('Status')).toBe(Math.ceil(6 * 7.5 + 68));
	});
	it('lets a longer label take two lines: its longer line counts (UI round 2, no. 11)', () => {
		expect(headerMin('Next action')).toBe(Math.ceil(6 * 7.5 + 68));
		expect(headerMin('Open leads')).toBe(Math.ceil(5 * 7.5 + 68));
		expect(headerMin('Their time now')).toBe(Math.ceil(8 * 7.5 + 68));
		expect(headerMin('Job title')).toBeLessThan(Math.ceil(9 * 7.5 + 68));
	});
	it('is the label at 7.5 px a letter plus 68 px for padding, menu and resize edge', () => {
		expect(headerMin('Follow-up')).toBe(Math.ceil(9 * 7.5 + 68));
		expect(headerMin('')).toBe(68);
	});
});
