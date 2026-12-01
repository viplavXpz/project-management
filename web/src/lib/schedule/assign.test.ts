import { describe, expect, it } from 'vitest';
import { NONE_MANY, assigneeChange, replacementOptions } from './assign';

const people = [
	{ id: 'a', name: 'Asha', access_ends_on: null },
	{ id: 'b', name: 'Ravi', access_ends_on: null },
	{ id: 'c', name: 'Meera', access_ends_on: null },
	{ id: 'old', name: 'Gone', access_ends_on: '2026-01-01' }
];

describe('the "to" picker of a milestone with several people (C-5)', () => {
	it('leaves out the people already on it, and anyone whose access has ended', () => {
		const out = replacementOptions(people, ['a', 'b'], '2026-12-01');
		expect(out.map((o) => o.value)).toEqual([NONE_MANY, 'c']);
	});

	it('nothing chosen is no change (it used to send "to" = someone already assigned)', () => {
		expect(assigneeChange({ people: ['a', 'b'], replacing: 'a', to: '' })).toBeNull();
	});

	it('replaces the chosen one with the new person, or with no one', () => {
		expect(assigneeChange({ people: ['a', 'b'], replacing: 'a', to: 'c' })).toEqual({ from: 'a', to: 'c' });
		expect(assigneeChange({ people: ['a', 'b'], replacing: 'b', to: NONE_MANY })).toEqual({ from: 'b', to: null });
	});

	it('never asks to give the work to someone already on it', () => {
		expect(assigneeChange({ people: ['a', 'b'], replacing: 'a', to: 'b' })).toBeNull();
	});
});

describe('one person or none', () => {
	it('is unchanged when the person is the same', () => {
		expect(assigneeChange({ people: ['a'], replacing: 'a', to: 'a' })).toBeNull();
	});
	it('reassigns, and unassigns with the empty choice', () => {
		expect(assigneeChange({ people: ['a'], replacing: 'a', to: 'c' })).toEqual({ from: 'a', to: 'c' });
		expect(assigneeChange({ people: ['a'], replacing: 'a', to: '' })).toEqual({ from: 'a', to: null });
		expect(assigneeChange({ people: [], replacing: '', to: 'c' })).toEqual({ from: null, to: 'c' });
		expect(assigneeChange({ people: [], replacing: '', to: '' })).toBeNull();
	});
});
