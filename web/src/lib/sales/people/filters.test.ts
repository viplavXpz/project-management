import { describe, expect, it } from 'vitest';
import { EMPTY_FILTERS, activeCount, fromQuery, toApiQuery, toQuery } from './filters';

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
