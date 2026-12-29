import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { headline, moreText, nextFocus, onSalesPage, pillText, putBack, without } from './needs-email';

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

	it('moves the focus to the next lead after a save, else the one before, else the heading', () => {
		const p = (id: string) => ({ id, name: id, company_name: null, status: 'CB', status_label: 'Call back' });
		const list = { total: 3, people: [p('a'), p('b'), p('c')] };
		expect(nextFocus(list, 'a')).toBe('b');
		expect(nextFocus(list, 'b')).toBe('c');
		expect(nextFocus(list, 'c')).toBe('b');
		expect(nextFocus({ total: 1, people: [p('a')] }, 'a')).toBeNull();
		expect(nextFocus(list, 'zz')).toBeNull();
	});

	it('the list: Enter waits for a save in flight, a dialog, nothing floats but the phone pill', () => {
		const card = readFileSync(fileURLToPath(new URL('./NeedsEmailCard.svelte', import.meta.url)), 'utf8');
		expect(card).toMatch(/if \(e\.key === 'Enter'\) \{\s*e\.preventDefault\(\);\s*if \(busy\) return;/);
		expect(card).toContain('<Dialog');
		// The floating pill is a phone's only, and never on Today (its header has the pill).
		expect(card).toContain("phone && shown && path !== '/sales/today'");
		expect(card).toContain('--needs-email-space');
	});

	it('puts a lead back where it was when its "won\'t share" is undone', () => {
		const p = (id: string) => ({ id, name: id, company_name: null, status: 'CB', status_label: 'Call back' });
		const list = { total: 5, people: [p('a'), p('c')] };
		expect(putBack(list, p('b'), 1)).toEqual({ total: 6, people: [p('a'), p('b'), p('c')] });
		expect(putBack(list, p('z'), 9).people.at(-1)?.id).toBe('z');
		// Listed already (a reload brought it): as it was.
		expect(putBack(list, p('a'), 0)).toBe(list);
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
