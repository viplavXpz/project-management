import { describe, expect, it } from 'vitest';
import { safeReturnTo, withFragment } from './return-to';

describe('safeReturnTo with a fragment', () => {
	it('keeps a #fragment', () => {
		expect(safeReturnTo('/projects/p1#change-abc')).toBe('/projects/p1#change-abc');
	});
	it('still refuses what is not a local path', () => {
		expect(safeReturnTo('//evil.example#x')).toBe('/');
		expect(safeReturnTo('https://evil.example')).toBe('/');
	});
});

describe('withFragment', () => {
	it('adds the page fragment to a path that has none', () => {
		expect(withFragment('/projects/p1', '#change-abc')).toBe('/projects/p1#change-abc');
	});
	it('keeps a fragment the path already has', () => {
		expect(withFragment('/projects/p1#plan', '#change-abc')).toBe('/projects/p1#plan');
	});
	it('ignores an empty, bare or unsafe fragment', () => {
		expect(withFragment('/projects/p1', '')).toBe('/projects/p1');
		expect(withFragment('/projects/p1', '#')).toBe('/projects/p1');
		expect(withFragment('/projects/p1', '#a b')).toBe('/projects/p1');
		expect(withFragment('/projects/p1', '#a\b')).toBe('/projects/p1');
	});
	it('does not turn a too long result into something else', () => {
		const long = '#' + 'a'.repeat(600);
		expect(withFragment('/p', long)).toBe('/p');
	});
});
