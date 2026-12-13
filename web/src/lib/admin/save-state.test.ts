import { describe, expect, it } from 'vitest';
import { saveGrey, saveNote, saveStage } from './save-state';

describe('the one Save behaviour', () => {
	it('is grey and says "Nothing has changed" until something changes, orange then, "Saved" after', () => {
		expect(saveStage({ dirty: false, busy: false, justSaved: false })).toBe('clean');
		expect(saveNote('clean')).toBe('Nothing has changed');
		expect(saveGrey('clean')).toBe(true);
		expect(saveStage({ dirty: true, busy: false, justSaved: false })).toBe('dirty');
		expect(saveGrey('dirty')).toBe(false);
		expect(saveStage({ dirty: false, busy: false, justSaved: true })).toBe('saved');
		expect(saveNote('saved')).toBe('Saved');
	});
	it('a change after saving takes "Saved" away, and saving says so', () => {
		expect(saveStage({ dirty: true, busy: false, justSaved: true })).toBe('dirty');
		expect(saveStage({ dirty: true, busy: true, justSaved: false })).toBe('saving');
		expect(saveNote('saving')).toBe('Saving');
	});
	it('counts the changes when the page knows them', () => {
		expect(saveNote('dirty', 1)).toBe('1 change not saved yet');
		expect(saveNote('dirty', 3)).toBe('3 changes not saved yet');
		expect(saveNote('dirty')).toBe('You have changes not saved yet');
	});
});
