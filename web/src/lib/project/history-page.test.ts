import { describe, expect, it } from 'vitest';
import { HISTORY_PAGE, MAX_SEARCH_PAGES, entryIdOf, hasMore } from './history-page';

describe('history page', () => {
	it('a short page is the last one', () => {
		expect(hasMore(HISTORY_PAGE)).toBe(true);
		expect(hasMore(HISTORY_PAGE - 1)).toBe(false);
		expect(hasMore(0)).toBe(false);
	});
	it('reads the entry out of the hash', () => {
		expect(entryIdOf('#entry-0192b3c4-d5e6-7f80-9a1b-c2d3e4f5a6b7')).toBe('0192b3c4-d5e6-7f80-9a1b-c2d3e4f5a6b7');
		expect(entryIdOf('#needs-you')).toBeNull();
		expect(entryIdOf('')).toBeNull();
		expect(entryIdOf('#entry-<script>')).toBeNull();
	});
	it('searches at most ten pages', () => {
		expect(MAX_SEARCH_PAGES).toBe(10);
	});
});
