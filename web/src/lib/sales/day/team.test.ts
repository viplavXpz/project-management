import { describe, expect, it } from 'vitest';
import { bookText, byMarketBody, groupSplitText, handOverGroups, keptText, nobodyElseText, sameMarket, teamMenu } from './team';

describe('a team row menu', () => {
	const act = { cover: () => {}, move: () => {} };

	it('has_cover_move_and_open_their_day_in_that_order', () => {
		const items = teamMenu({ rep_id: 'abc', name: 'Ravi' }, act);
		expect(items.map((i) => ('label' in i ? i.label : i.type))).toEqual(['Cover for leave', 'Move their leads to…', 'Open their day']);
	});

	it('open_their_day_is_a_link_to_their_day', () => {
		const items = teamMenu({ rep_id: 'abc', name: 'Ravi' }, act);
		expect(items.find((i) => 'label' in i && i.label === 'Open their day')).toMatchObject({ href: '/sales/today?rep=abc' });
	});

	it('has_no_role_control_for_anyone', () => {
		const labels = teamMenu({ rep_id: 'abc', name: 'Ravi' }, act).map((i) => ('label' in i ? i.label : ''));
		expect(labels.join(' ')).not.toMatch(/role/i);
	});

	it('the_handlers_belong_to_the_row_chosen', () => {
		let seen = '';
		const items = teamMenu({ rep_id: 'abc', name: 'Ravi' }, { cover: (id) => (seen = `cover ${id}`), move: (id) => (seen = `move ${id}`) });
		const run = (label: string) => {
			const i = items.find((x) => 'label' in x && x.label === label);
			if (i && 'onselect' in i) i.onselect?.();
		};
		run('Cover for leave');
		expect(seen).toBe('cover abc');
		run('Move their leads to…');
		expect(seen).toBe('move abc');
	});
});

describe('cover and hand-over stay in the market', () => {
	const reps = [
		{ user_id: 'ravi', market: 'india' as const, is_lead: false },
		{ user_id: 'rina', market: 'india' as const, is_lead: false },
		{ user_id: 'tom', market: 'international' as const, is_lead: false },
		{ user_id: 'lata', market: null, is_lead: true },
		{ user_id: 'new', market: null, is_lead: false }
	];
	const ids = (person: (typeof reps)[number]) => sameMarket(reps, person).map((r) => r.user_id);

	it('offers the same market and the sales manager', () => {
		expect(ids(reps[0])).toEqual(['rina', 'lata']);
		expect(ids(reps[2])).toEqual(['lata']);
	});

	it('offers everyone else when the person has no market', () => {
		expect(ids(reps[3])).toEqual(['ravi', 'rina', 'tom', 'new']);
	});

	it('says when nobody is left, and which leads stayed', () => {
		expect(nobodyElseText('india')).toBe('Nobody else works India.');
		expect(keptText([{ market: 'international', people: 2 }])).toBe('2 International leads stayed: nobody chosen works International.');
		expect(keptText([])).toBe('');
	});
});

describe('moving a leaver\'s leads by market', () => {
	const reps = [
		{ user_id: 'ravi', name: 'Ravi', market: 'india' as const, is_lead: false },
		{ user_id: 'asha', name: 'Asha', market: 'india' as const, is_lead: false },
		{ user_id: 'tom', name: 'Tom', market: 'international' as const, is_lead: false },
		{ user_id: 'lata', name: 'Lata', market: null, is_lead: true },
		{ user_id: 'new', name: 'New', market: null, is_lead: false }
	];
	const book = [
		{ market: 'international' as const, people: 3 },
		{ market: 'india' as const, people: 12 }
	];

	it('asks for takers per market the leaver holds leads in, India first', () => {
		const g = handOverGroups(book, reps, 'ravi');
		expect(g.map((x) => [x.market, x.people, x.takers.map((t) => t.user_id)])).toEqual([
			['india', 12, ['asha', 'lata']],
			['international', 3, ['tom', 'lata']]
		]);
		expect(handOverGroups([{ market: 'india', people: 0 }], reps, 'ravi')).toEqual([]);
	});

	it('says what happens to each market', () => {
		const [india, abroad] = handOverGroups(book, reps, 'ravi');
		expect(groupSplitText(india, ['asha'], 'Ravi')).toBe('India: Asha gets all 12.');
		expect(groupSplitText(india, ['asha', 'lata'], 'Ravi')).toBe('India: Asha gets 6 and Lata gets 6.');
		expect(groupSplitText(abroad, ['asha'], 'Ravi')).toBe('International: nobody chosen, so the 3 leads stay with Ravi.');
		// As the server splits: evenly, lead by lead, the first listed getting one more.
		expect(groupSplitText(abroad, ['tom', 'lata'], 'Ravi')).toBe('International: Tom gets 2 and Lata gets 1.');
		expect(groupSplitText({ ...india, people: 7, takers: [...india.takers, reps[2]] }, ['asha', 'lata', 'tom'], 'Ravi')).toBe('India: Asha gets 3, Lata gets 2 and Tom gets 2.');
		expect(bookText('Ravi', handOverGroups(book, reps, 'ravi'))).toBe('Ravi holds 12 India leads and 3 International leads.');
		// Each group's own takers, in the order listed: the sales manager may be in both.
		const g = handOverGroups(book, reps, 'ravi');
		expect(byMarketBody(g, { india: ['lata', 'asha'], international: ['lata', 'ravi'] })).toEqual({ india: ['asha', 'lata'], international: ['lata'] });
		expect(byMarketBody(g, {})).toEqual({ india: [], international: [] });
		expect(bookText('Ravi', [])).toBe('Ravi holds no leads now, so nothing will move.');
	});
});
