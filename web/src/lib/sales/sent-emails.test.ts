import { describe, expect, it } from 'vitest';
import { countLine, sentQuery, withFilters } from './sent-emails';

describe('sent emails', () => {
	it('asks only for the filters that have a value', () => {
		expect(sentQuery(new URLSearchParams('rep_id=u1&from=&market=india&x=1'))).toBe('rep_id=u1&market=india');
	});

	it('goes back to the first page when a filter changes', () => {
		expect(withFilters('?page=3&market=india', { replied: 'true' })).toBe('?market=india&replied=true');
		expect(withFilters('?market=india', { page: '2' })).toBe('?market=india&page=2');
		expect(withFilters('?market=india', { market: '' })).toBe('?');
	});

	it('counts the rows', () => {
		expect(countLine(1, 1, 50, 1)).toBe('1 email');
		expect(countLine(120, 2, 50, 50)).toBe('51 to 100 of 120 emails');
	});
});
