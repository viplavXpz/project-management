import { describe, expect, it } from 'vitest';
import { EMPTY_FILTERS, activeCount, countryOptions, fromQuery, toApiQuery, toQuery } from './filters';

describe('filters', () => {
	it('round trips through the address', () => {
		const f = {
			...EMPTY_FILTERS,
			q: 'anita rao',
			status: 'CB',
			follow_up: 'late' as const,
			unassigned: true
		};
		const q = toQuery(f);
		expect(fromQuery(new URLSearchParams(q))).toEqual(f);
	});
	it('writes nothing for an empty filter', () => {
		expect(toQuery(EMPTY_FILTERS)).toBe('');
		expect(activeCount(EMPTY_FILTERS)).toBe(0);
	});
	it('reads an unknown follow-up as none set, and cuts a long search', () => {
		const f = fromQuery(new URLSearchParams({ follow_up: 'soon', q: 'x'.repeat(300) }));
		expect(f.follow_up).toBe('');
		expect(f.q.length).toBe(100);
	});
	it('counts what is on', () => {
		expect(activeCount({ ...EMPTY_FILTERS, q: 'a', status: 'CB' })).toBe(2);
	});
	it('adds the paging for the API', () => {
		const p = new URLSearchParams(toApiQuery({ ...EMPTY_FILTERS, status: 'CB' }, 'abc', 25));
		expect(p.get('status')).toBe('CB');
		expect(p.get('cursor')).toBe('abc');
		expect(p.get('limit')).toBe('25');
	});
	it('escapes what is typed', () => {
		const q = toQuery({ ...EMPTY_FILTERS, q: 'a&b=c %' });
		expect(fromQuery(new URLSearchParams(q)).q).toBe('a&b=c %');
	});
});

describe('countryOptions', () => {
	it('lists_the_countries_in_use_by_name_after_any_country', () => {
		const o = countryOptions(['IN', 'AE', 'GB'], '');
		expect(o[0]).toEqual({ value: '', label: 'Any country' });
		expect(o.slice(1)).toEqual([
			{ value: 'IN', label: 'India' },
			{ value: 'GB', label: 'United Kingdom' },
			{ value: 'AE', label: 'United Arab Emirates' }
		].sort((a, b) => a.label.localeCompare(b.label)));
	});
	it('has_each_country_once_whatever_the_case', () => {
		expect(countryOptions(['in', 'IN', ' in '], '').map((o) => o.value)).toEqual(['', 'IN']);
	});
	it('keeps_the_chosen_country_even_when_nobody_is_there_any_more', () => {
		expect(countryOptions([], 'FR').map((o) => o.value)).toEqual(['', 'FR']);
	});
	it('shows_the_code_for_a_code_that_is_not_a_country', () => {
		expect(countryOptions(['ZZ'], '')[1]).toEqual({ value: 'ZZ', label: 'ZZ' });
	});
});
