import { describe, expect, it } from 'vitest';
import { headline, modeFor, moreText, onSalesPage, pillText, stored, without } from './needs-email';

describe('the needs-email card', () => {
	it('says how many', () => {
		expect(headline(1)).toBe('1 lead needs an email');
		expect(headline(3)).toBe('3 leads need an email');
		expect(pillText(1)).toBe('1 needs an email');
		expect(pillText(44)).toBe('44 need an email');
		expect(moreText(20, 44)).toContain('Showing 20 of 44');
		expect(moreText(3, 3)).toBe('');
	});

	it('shows on the sales pages only', () => {
		for (const p of ['/sales', '/sales/today', '/sales/people/abc']) expect(onSalesPage(p), p).toBe(true);
		for (const p of ['/', '/projects', '/settings/sales', '/salesy']) expect(onSalesPage(p), p).toBe(false);
	});

	it('keeps a fold for the day, and is a card again the next day', () => {
		expect(modeFor(null, '2026-12-23')).toBe('card');
		expect(modeFor(stored('folded', '2026-12-23'), '2026-12-23')).toBe('folded');
		expect(modeFor(stored('open', '2026-12-23'), '2026-12-23')).toBe('open');
		expect(modeFor(stored('folded', '2026-12-22'), '2026-12-23')).toBe('card');
		expect(modeFor('not json', '2026-12-23')).toBe('card');
		expect(modeFor(JSON.stringify({ day: '2026-12-23', mode: 'odd' }), '2026-12-23')).toBe('card');
	});

	it('drops a lead once its email is added or it is marked', () => {
		const list = {
			total: 3,
			people: [
				{ id: 'a', name: 'A', company_name: null, status: 'CB', status_label: 'Call back' },
				{ id: 'b', name: 'B', company_name: null, status: 'DC', status_label: 'Discovery call done' }
			]
		};
		expect(without(list, 'a')).toEqual({ total: 2, people: [list.people[1]] });
		expect(without(list, 'zz')).toEqual(list);
	});
});
