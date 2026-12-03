import { describe, expect, it } from 'vitest';
import {
	detailOf,
	emptyWords,
	groupPeople,
	handedOverLine,
	passedOnLine,
	showSearch,
	toPickPeople,
	type Colleague
} from './pass-on-rules';

const today = '2026-12-03';
const c = (o: Partial<Colleague>): Colleague => ({
	user_id: 'u',
	name: 'Meera Nair',
	freelancer: false,
	on_project: false,
	free_from: today,
	busy_days: 0,
	suggested: true,
	checked_last: false,
	...o
});

describe('words under a name', () => {
	it('says free this week, free from tomorrow, busy N of 5 days', () => {
		expect(detailOf(c({}), today)).toBe('free this week');
		expect(detailOf(c({ busy_days: 1, free_from: '2026-12-04' }), today)).toBe('free from tomorrow');
		expect(detailOf(c({ suggested: false, busy_days: 3, free_from: null }), today)).toBe('busy 3 of 5 days');
		expect(detailOf(c({ suggested: false, busy_days: 5, free_from: null }), today)).toBe('busy 5 of 5 days');
	});
	it('says who checked the last one', () => {
		expect(detailOf(c({ checked_last: true }), today)).toBe('free this week, checked the last one');
		expect(detailOf(c({ checked_last: true, on_project: true }), today)).toBe('free this week, checked the last one');
	});
	it('an empty list says so in its own words, a search without a hit in another', () => {
		expect(emptyWords(0, '')).toBe('There is nobody to choose right now.');
		expect(emptyWords(0, 'Nobody can check it.')).toBe('Nobody can check it.');
		expect(emptyWords(4, 'Nobody can check it.')).toBe('No one matches.');
	});
	it('puts freelancer and on this project in front', () => {
		expect(
			detailOf(c({ freelancer: true, on_project: true, suggested: false, busy_days: 2, free_from: null }), today)
		).toBe('freelancer, on this project, busy 2 of 5 days');
	});
});

describe('groups and search', () => {
	const people = toPickPeople(
		[
			c({ user_id: '1', name: 'Meera Nair' }),
			c({ user_id: '2', name: 'Omar Siddiqui', busy_days: 1, free_from: '2026-12-04' }),
			c({ user_id: '3', name: 'Lena Fischer', suggested: false, busy_days: 3, free_from: null })
		],
		today
	);
	it('splits Suggested and Everyone else, keeping the order', () => {
		const g = groupPeople(people, '');
		expect(g.first.map((p) => p.name)).toEqual(['Meera Nair', 'Omar Siddiqui']);
		expect(g.rest.map((p) => p.name)).toEqual(['Lena Fischer']);
	});
	it('filters by name', () => {
		const g = groupPeople(people, ' len');
		expect(g.first).toEqual([]);
		expect(g.rest).toHaveLength(1);
	});
	it('offers search from 9 people up', () => {
		expect(showSearch(8)).toBe(false);
		expect(showSearch(9)).toBe(true);
	});
});

describe('lines', () => {
	it('reads who handed it over, with or without a reason', () => {
		expect(handedOverLine({ from_name: 'Arjun Mehta', reason: 'Booked on Halden until Friday' })).toBe(
			'From Arjun: \u201CBooked on Halden until Friday\u201D'
		);
		expect(handedOverLine({ from_name: 'Arjun Mehta', reason: null })).toBe('From Arjun');
	});
	it('says what was passed on', () => {
		expect(passedOnLine(1, 'Meera Nair')).toBe('1 comment passed on to Meera Nair');
		expect(passedOnLine(3, 'Meera Nair')).toBe('3 comments passed on to Meera Nair');
	});
});
