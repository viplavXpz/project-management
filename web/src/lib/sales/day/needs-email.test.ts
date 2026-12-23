import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { headline, modeFor, moreText, nextFocus, onSalesPage, pillText, startMode, stored, without } from './needs-email';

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

	it('keeps a fold or the open list on its page only, and is a card again on the next page or day', () => {
		const day = '2026-12-23';
		expect(modeFor(null, day, '/sales/today')).toBe('card');
		expect(modeFor(stored('folded', day, '/sales/today'), day, '/sales/today')).toBe('folded');
		// The next page: the card is back.
		expect(modeFor(stored('folded', day, '/sales/today'), day, '/sales/people')).toBe('card');
		// The next day: back too.
		expect(modeFor(stored('folded', '2026-12-22', '/sales/today'), day, '/sales/today')).toBe('card');
		// The open list holds on its page too: the next page shows the one line (UI review, 23 Dec).
		expect(modeFor(stored('open', day, '/sales/today'), day, '/sales/today')).toBe('open');
		expect(modeFor(stored('open', day, '/sales/today'), day, '/sales/people')).toBe('card');
		expect(modeFor(stored('open', '2026-12-22', '/sales/today'), day, '/sales/today')).toBe('card');
		expect(modeFor('not json', day, '/sales')).toBe('card');
		expect(modeFor(JSON.stringify({ day, mode: 'odd' }), day, '/sales')).toBe('card');
		// A phone starts with the pill; a card chosen on the page holds there.
		expect(startMode(true)).toBe('folded');
		expect(startMode(false)).toBe('card');
		expect(modeFor(null, day, '/sales/today', startMode(true))).toBe('folded');
		expect(modeFor(stored('card', day, '/sales/today'), day, '/sales/today', 'folded')).toBe('card');
		expect(modeFor(stored('card', day, '/sales/today'), day, '/sales/people', 'folded')).toBe('folded');
	});

	it('moves the focus to the next lead after a save, else the one before, else the heading', () => {
		const p = (id: string) => ({ id, name: id, company_name: null, status: 'CB', status_label: 'Call back' });
		const list = { total: 3, people: [p('a'), p('b'), p('c')] };
		expect(nextFocus(list, 'a')).toBe('b');
		expect(nextFocus(list, 'b')).toBe('c');
		expect(nextFocus(list, 'c')).toBe('b');
		expect(nextFocus({ total: 1, people: [p('a')] }, 'a')).toBeNull();
		expect(nextFocus(list, 'zz')).toBeNull();
	});

	it('the card: Enter waits for a save in flight, the day is read again, the toasts keep their place', () => {
		const card = readFileSync(fileURLToPath(new URL('./NeedsEmailCard.svelte', import.meta.url)), 'utf8');
		expect(card).toMatch(/if \(e\.key === 'Enter'\) \{\s*e\.preventDefault\(\);\s*if \(busy\) return;/);
		// The toasts keep their one place (UI audit, 23 Dec: lifted over the card they stood mid-page).
		expect(card).not.toContain('data-toast-above');
		expect(card).toContain('--needs-email-space');
		expect(card).not.toMatch(/const day = \$derived\(repZone\.today\(\)\)/);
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
