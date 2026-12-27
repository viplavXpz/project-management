import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { carryMode, headline, keepMode, modeFor, moreText, nextFocus, onSalesPage, pillText, putBack, readMode, startMode, stored, without } from './needs-email';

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

	it('the card: Enter waits for a save in flight, the day is read again, the toasts keep clear', () => {
		const card = readFileSync(fileURLToPath(new URL('./NeedsEmailCard.svelte', import.meta.url)), 'utf8');
		expect(card).toMatch(/if \(e\.key === 'Enter'\) \{\s*e\.preventDefault\(\);\s*if \(busy\) return;/);
		// A phone: the toasts lift over the pill (UX round 2, no. 3); wider, they step aside of the
		// card and keep their low place (UI round 2, no. 10; UI audit 23 Dec: lifted, they stood mid-page).
		expect(card).toContain("data-toast-above={phone ? '' : undefined}");
		expect(card).toContain("data-toast-beside={phone ? undefined : ''}");
		expect(card).toContain('--needs-email-space');
		expect(card).not.toMatch(/const day = \$derived\(repZone\.today\(\)\)/);
		// The open list on a phone is the kit's Dialog (UX round 2, no. 2), not a section over a backdrop.
		expect(card).toContain('<Dialog');
		expect(card).not.toContain('class="backdrop"');
	});

	describe('keeps the choice across the rep\'s zone arriving (test coverage round 2, no. 19)', () => {
		let store: Map<string, string>;
		beforeEach(() => {
			store = new Map();
			(globalThis as { sessionStorage?: unknown }).sessionStorage = {
				getItem: (k: string) => store.get(k) ?? null,
				setItem: (k: string, v: string) => void store.set(k, v)
			};
		});
		afterEach(() => {
			delete (globalThis as { sessionStorage?: unknown }).sessionStorage;
		});

		it('a choice made under the browser\'s day survives the move to the rep\'s day', () => {
			// A browser in UTC at 19:00 on 23 Dec: the rep in India is on 24 Dec already.
			keepMode('open', '2026-12-23', '/sales/today');
			carryMode('2026-12-23', '2026-12-24', '/sales/today');
			expect(readMode('2026-12-24', '/sales/today', 'folded')).toBe('open');
		});

		it('only the same page, and only from the day it was kept under', () => {
			keepMode('open', '2026-12-23', '/sales/today');
			carryMode('2026-12-22', '2026-12-24', '/sales/today');
			expect(readMode('2026-12-24', '/sales/today', 'card')).toBe('card');
			carryMode('2026-12-23', '2026-12-24', '/sales/people');
			expect(readMode('2026-12-24', '/sales/people', 'card')).toBe('card');
		});

		it('without the carry (a day that changed with the clock) the choice is forgotten', () => {
			keepMode('folded', '2026-12-23', '/sales/today');
			expect(readMode('2026-12-24', '/sales/today', 'card')).toBe('card');
		});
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
