import { describe, expect, it } from 'vitest';
import { marketHint, mergeMarketLine, misfitLine, misfitsLink } from './counts';
import { freshLine, groups, keptLine, listDetail, listMarketBody, listMarketProblem, listPeopleHref, move, swapIn, takersFor, toPoolLine, toTop } from './order';

describe('ordering lists', () => {
	it('up_and_down_move_one_place_and_stop_at_the_ends', () => {
		expect(move(['a', 'b', 'c'], 1, -1)).toEqual(['b', 'a', 'c']);
		expect(move(['a', 'b', 'c'], 1, 1)).toEqual(['a', 'c', 'b']);
		expect(move(['a', 'b', 'c'], 0, -1)).toEqual(['a', 'b', 'c']);
		expect(move(['a', 'b', 'c'], 2, 1)).toEqual(['a', 'b', 'c']);
		expect(move(['a'], 0, 1)).toEqual(['a']);
	});
});

describe('the lists page (27 Dec 2026)', () => {
	const l = (id: string, section?: 'order' | 'used_up' | 'archived') => ({ id, section });

	it('splits the lists into the order, used up and archived, keeping the server order', () => {
		const g = groups([l('a', 'used_up'), l('b', 'order'), l('c', 'archived'), l('d'), l('e', 'used_up')]);
		expect(g.order.map((x) => x.id)).toEqual(['b', 'd']);
		expect(g.usedUp.map((x) => x.id)).toEqual(['a', 'e']);
		expect(g.archived.map((x) => x.id)).toEqual(['c']);
	});

	it('swaps two lists of the order and leaves the used-up and archived lists in their slots', () => {
		// b and d are in the order; a (used up) and c (archived) sit between them.
		expect(swapIn(['a', 'b', 'c', 'd'], 'd', 'b')).toEqual(['a', 'd', 'c', 'b']);
		expect(swapIn(['a', 'b'], 'a', 'x')).toEqual(['a', 'b']);
		expect(swapIn(['a', 'b'], 'a', 'a')).toEqual(['a', 'b']);
	});

	it('moves a list above every list, the used-up ones too', () => {
		expect(toTop(['a', 'b', 'c', 'd'], 'c')).toEqual(['c', 'a', 'b', 'd']);
		const all = ['a', 'b'];
		expect(toTop(all, 'a')).toBe(all);
		expect(toTop(all, 'x')).toBe(all);
	});

	it("opens People filtered to the list, with the people page's own filter", () => {
		expect(listPeopleHref('l-1')).toBe('/sales/people?f=list%3Aany_of%3Al-1');
	});

	it('says how many fresh leads are left of the people', () => {
		expect(freshLine(34, 1200)).toBe('34 of 1,200 fresh left');
		expect(freshLine(0, 0)).toBe('0 of 0 fresh left');
	});
});

describe('the lists and their markets', () => {
	const list = { people: 3, unassigned: 1, called: 2, meetings: 0 };
	it('says_each_lists_market_and_the_leads_of_another', () => {
		expect(listDetail({ ...list, market: 'india', other_market: 0 })).toBe('India · 3 people, 2 called, 0 in meetings');
		expect(listDetail({ ...list, market: 'international', other_market: 2 })).toMatch(/^International · .*, 2 of another market$/);
	});
	it('offers_the_new_markets_sdrs_and_the_sales_manager', () => {
		const reps = [
			{ user_id: '1', name: 'Asha', market: 'india' as const, is_lead: false },
			{ user_id: '2', name: 'Ben', market: 'international' as const, is_lead: false },
			{ user_id: '3', name: 'Lena', market: null, is_lead: true }
		];
		expect(takersFor(reps, 'international').map((r) => r.user_id)).toEqual(['2', '3']);
	});
	it('sends_who_takes_them_only_when_the_leads_move_and_some_were_worked', () => {
		expect(listMarketBody('international', 4, true, 2, 'r1')).toEqual({ market: 'international', move_leads: true, to: 'r1' });
		expect(listMarketBody('international', 4, false, 2, 'r1')).toEqual({ market: 'international', move_leads: false, to: null });
		expect(listMarketBody('india', 4, true, 0, 'r1')).toEqual({ market: 'india', move_leads: true, to: null });
		expect(listMarketBody('india', 0, false, 0, '')).toEqual({ market: 'india', move_leads: true, to: null });
	});
});

describe('the words of an import about markets', () => {
	it('flags_the_leads_that_do_not_fit', () => {
		expect(misfitLine(3, 'international')).toBe('3 leads have a number or country outside International. They stay in the list.');
		expect(misfitLine(1, 'india')).toBe('1 lead has a number or country outside India. It stays in the list.');
	});
	it('says_what_a_merge_keeps_when_the_markets_differ', () => {
		expect(mergeMarketLine('international', 'india')).toEqual({ lead: 'This lead: India', keeps: 'Merged, the lead keeps India.' });
		expect(mergeMarketLine('india', 'india')).toEqual({ lead: 'This lead: India', keeps: '' });
	});
	it('hints_at_a_suggested_market_or_asks', () => {
		expect(marketHint('india')).toBe("Suggested from the leads' countries. You can change it.");
		expect(marketHint(null)).toBe('Choose the market of this list.');
	});
});

describe("a list's market changed", () => {
	it('needs a choice, and the other market', () => {
		expect(listMarketProblem('', 'india')).toBe('Choose a market.');
		expect(listMarketProblem('india', 'india')).toBe('Choose the other market: this list is India now.');
		expect(listMarketProblem('international', 'india')).toBe('');
		expect(listMarketProblem('india', null)).toBe('');
	});

	it('says how many leads go back to the fresh pool', () => {
		expect(toPoolLine(12, 'international')).toBe('12 leads never called go back to the International fresh pool.');
		expect(toPoolLine(1, 'india')).toBe('1 lead never called goes back to the India fresh pool.');
		expect(toPoolLine(0, 'india')).toBe('');
	});
});

describe("an import's misfits", () => {
	it("open only that import's list when its id is known", () => {
		expect(misfitsLink('l-1')).toEqual({ href: '/sales/people?f=list%3Aany_of%3Al-1&f=market_fit:no', label: 'See them' });
		expect(misfitsLink(null)).toEqual({ href: '/sales/people?f=market_fit:no', label: 'See every lead outside its market' });
	});
});

describe("a list's leads that keep their SDR", () => {
	it('are counted', () => {
		expect(keptLine(3)).toBe('3 stay with their SDR.');
		expect(keptLine(1)).toBe('1 stays with their SDR.');
		expect(keptLine(0)).toBe('');
		expect(keptLine(undefined)).toBe('');
	});
});
