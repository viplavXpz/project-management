import { describe, expect, it } from 'vitest';
import { step, suggestions } from './suggest';

describe('suggestions', () => {
	const names = ['Kestrel Films', 'Acme Foods', 'North Kestrel', 'Beta'];
	it('offers every known name while nothing is typed', () => {
		expect(suggestions(names, '  ')).toEqual(names);
	});
	it('puts the names that start with the typed text first, whatever the case', () => {
		expect(suggestions(names, 'kes')).toEqual(['Kestrel Films', 'North Kestrel']);
	});
	it('offers nothing for a new name', () => {
		expect(suggestions(names, 'Zed')).toEqual([]);
	});
	it('keeps the list short', () => {
		expect(suggestions(Array.from({ length: 30 }, (_, i) => `Client ${i}`), 'client')).toHaveLength(8);
	});
});

describe('step', () => {
	it('starts at the first row going down and the last going up', () => {
		expect(step(-1, 1, 3)).toBe(0);
		expect(step(-1, -1, 3)).toBe(2);
	});
	it('wraps at both ends', () => {
		expect(step(2, 1, 3)).toBe(0);
		expect(step(0, -1, 3)).toBe(2);
	});
	it('has no row in an empty list', () => {
		expect(step(0, 1, 0)).toBe(-1);
	});
});
