import { describe, expect, it } from 'vitest';
import { inTab, tabFromAddress, tabParam } from './market-tabs';
import type { ViewFilter } from '$lib/ui/table/view';

const at = (query: string) => tabFromAddress(new URLSearchParams(query));

describe('the market tabs', () => {
	it('reads the tab from market=, else an old filter link, else India', () => {
		expect(at('')).toBe('india');
		expect(at('market=international')).toBe('international');
		expect(at('market=mars')).toBe('india');
		expect(at('f=market:any_of:international')).toBe('international');
		expect(at('f=market:none_of:india')).toBe('international');
		expect(at('f=market:any_of:india,international')).toBe('india');
		expect(at('market=india&f=market:any_of:international')).toBe('india');
	});

	it('asks with the tab alone, whatever market a saved view holds', () => {
		const view = { filters: [{ column: 'market', cond: 'any_of', values: ['india'] }, { column: 'name', cond: 'contains', values: ['a'] }] };
		expect(inTab(view, 'international', 'people').filters).toEqual([view.filters[1], { column: 'market', cond: 'any_of', values: ['international'] }]);
		expect(inTab(view, null, 'people')).toBe(view);
	});

	it('puts a company with no lead under India', () => {
		const none = { filters: [] as ViewFilter[] };
		expect(inTab(none, 'india', 'companies').filters[0].values).toEqual(['india', '_none']);
		expect(inTab(none, 'international', 'companies').filters[0].values).toEqual(['international']);
		expect(inTab(none, 'india', 'people').filters[0].values).toEqual(['india']);
	});

	it('keeps India out of the address', () => {
		expect(tabParam(null)).toBe('');
		expect(tabParam('india')).toBe('');
		expect(tabParam('international')).toBe('market=international');
	});
});
