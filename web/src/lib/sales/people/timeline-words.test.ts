import { describe, expect, it } from 'vitest';
import { entryLabel, entryLine, shortWhen } from './timeline-words';

describe('timeline words', () => {
	it('knows the change kind', () => {
		expect(entryLabel('change')).toBe('Changed');
		expect(entryLine({ kind: 'change', summary: 'Follow-up set to Mon 14 Dec' })).toBe('Follow-up set to Mon 14 Dec');
	});
	it('a change without words names its field', () => {
		expect(entryLine({ kind: 'change', summary: '', data: { field: 'list' } })).toBe('List changed.');
		expect(entryLine({ kind: 'change', summary: '' })).toBe('Something was changed.');
	});
	it('an unknown kind is a neutral line, never a crash', () => {
		expect(entryLabel('from_the_future')).toBe('Update');
		expect(entryLine({ kind: 'from_the_future', summary: null })).toBe('Updated.');
		expect(entryLine({ kind: 'from_the_future', summary: 'Said this' })).toBe('Said this');
	});
});

describe('a history row\'s short time', () => {
	const now = new Date('2026-12-13T10:00:00Z');
	it('says Today and Yesterday', () => {
		expect(shortWhen('2026-12-13T05:30:00Z', 'Asia/Kolkata', now)).toBe('Today 11:00 am');
		expect(shortWhen('2026-12-12T17:39:00Z', 'Asia/Kolkata', now)).toBe('Yesterday 11:09 pm');
	});
	it('writes an older day with its weekday, and the year only for another year', () => {
		expect(shortWhen('2026-12-10T08:00:00Z', 'Asia/Kolkata', now)).toBe('Thu 10 Dec, 1:30 pm');
		expect(shortWhen('2025-12-10T08:00:00Z', 'Asia/Kolkata', now)).toBe('Wed 10 Dec 2025, 1:30 pm');
	});
	it('gives a time it cannot read back unchanged', () => {
		expect(shortWhen('soon', 'Asia/Kolkata', now)).toBe('soon');
	});
});
