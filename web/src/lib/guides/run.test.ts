import { describe, expect, it } from 'vitest';
import { GUIDES } from './catalogue';
import { guides } from './run.svelte';

describe('guides', () => {
	it('start with an unknown id returns false and starts nothing', () => {
		expect(guides.start('no-such-guide')).toBe(false);
		expect(guides.active).toBeNull();
	});

	it('list() is the catalogue', () => {
		expect(guides.list()).toEqual(GUIDES);
	});
});
