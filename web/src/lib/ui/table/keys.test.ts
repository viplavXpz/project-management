import { describe, expect, it } from 'vitest';
import { gridKey, hintWanted, isTyping, keysLine, keysShort, resizeKey } from './keys';

const sel = { editing: false, editable: true };
const edit = { editing: true, editable: true };

describe('a selected cell', () => {
	it('moves with the arrows', () => {
		expect(gridKey({ key: 'ArrowDown' }, sel)).toEqual({ type: 'move', dir: 'down' });
		expect(gridKey({ key: 'ArrowUp' }, sel)).toEqual({ type: 'move', dir: 'up' });
		expect(gridKey({ key: 'ArrowLeft' }, sel)).toEqual({ type: 'move', dir: 'left' });
		expect(gridKey({ key: 'ArrowRight' }, sel)).toEqual({ type: 'move', dir: 'right' });
	});
	it('jumps with Home, End, Ctrl+Home, Ctrl+End and pages by ten', () => {
		expect(gridKey({ key: 'Home' }, sel)).toEqual({ type: 'jump', to: 'rowStart' });
		expect(gridKey({ key: 'End' }, sel)).toEqual({ type: 'jump', to: 'rowEnd' });
		expect(gridKey({ key: 'Home', ctrlKey: true }, sel)).toEqual({ type: 'jump', to: 'top' });
		expect(gridKey({ key: 'End', metaKey: true }, sel)).toEqual({ type: 'jump', to: 'bottom' });
		expect(gridKey({ key: 'PageDown' }, sel)).toEqual({ type: 'page', rows: 10 });
		expect(gridKey({ key: 'PageUp' }, sel)).toEqual({ type: 'page', rows: -10 });
	});
	it('edits with Enter, F2 or typing, when the cell can be edited', () => {
		expect(gridKey({ key: 'Enter' }, sel)).toEqual({ type: 'edit', typed: '' });
		expect(gridKey({ key: 'F2' }, sel)).toEqual({ type: 'edit', typed: '' });
		expect(gridKey({ key: 'a' }, sel)).toEqual({ type: 'edit', typed: 'a' });
		expect(gridKey({ key: 'A', shiftKey: true }, sel)).toEqual({ type: 'edit', typed: 'A' });
	});
	it('opens the lead on Enter, and does nothing on F2 or typing, when it cannot be edited', () => {
		const ro = { editing: false, editable: false };
		expect(gridKey({ key: 'Enter' }, ro)).toEqual({ type: 'open' });
		expect(gridKey({ key: 'F2' }, ro)).toBeNull();
		expect(gridKey({ key: 'a' }, ro)).toBeNull();
	});
	it('ticks the row with Space and does not treat Space as typing', () => {
		expect(gridKey({ key: ' ' }, sel)).toEqual({ type: 'tick' });
		expect(isTyping({ key: ' ' })).toBe(false);
	});
	it('moves with Tab and Shift+Tab', () => {
		expect(gridKey({ key: 'Tab' }, sel)).toEqual({ type: 'tab', dir: 'right' });
		expect(gridKey({ key: 'Tab', shiftKey: true }, sel)).toEqual({ type: 'tab', dir: 'left' });
	});
	it('leaves shortcuts (Ctrl+C, Alt+letter) and named keys to the browser', () => {
		expect(gridKey({ key: 'c', ctrlKey: true }, sel)).toBeNull();
		expect(gridKey({ key: 'f', altKey: true }, sel)).toBeNull();
		expect(gridKey({ key: 'Shift' }, sel)).toBeNull();
		expect(gridKey({ key: 'Escape' }, sel)).toBeNull();
	});
});

describe('a cell being edited', () => {
	it('saves and moves down on Enter, up on Shift+Enter', () => {
		expect(gridKey({ key: 'Enter' }, edit)).toEqual({ type: 'save', move: 'down' });
		expect(gridKey({ key: 'Enter', shiftKey: true }, edit)).toEqual({ type: 'save', move: 'up' });
	});
	it('saves and moves right on Tab, left on Shift+Tab', () => {
		expect(gridKey({ key: 'Tab' }, edit)).toEqual({ type: 'save', move: 'right' });
		expect(gridKey({ key: 'Tab', shiftKey: true }, edit)).toEqual({ type: 'save', move: 'left' });
	});
	it('cancels on Escape and leaves every other key to the editor', () => {
		expect(gridKey({ key: 'Escape' }, edit)).toEqual({ type: 'cancel' });
		expect(gridKey({ key: 'a' }, edit)).toBeNull();
		expect(gridKey({ key: 'ArrowLeft' }, edit)).toBeNull();
		expect(gridKey({ key: ' ' }, edit)).toBeNull();
	});
});

describe('the resize handle', () => {
	it('answers to the left and right arrows only', () => {
		expect(resizeKey({ key: 'ArrowRight' })).toBe(1);
		expect(resizeKey({ key: 'ArrowLeft' })).toBe(-1);
		expect(resizeKey({ key: 'ArrowUp' })).toBeNull();
	});
});

describe('the keys line', () => {
	it('says what Enter does on an editable table and names the row', () => {
		const line = keysLine({ editable: true, selectable: true, rowNoun: 'lead' });
		expect(line).toContain('Enter changes it');
		expect(line).toContain('opens the lead');
		expect(line).toContain('Space ticks the row');
		expect(keysLine({ editable: false, selectable: false, rowNoun: 'company' })).toBe('Arrows move. Enter or Ctrl+Enter opens the company.');
	});
	it('has a short line for the hint', () => {
		expect(keysShort({ editable: true, rowNoun: 'lead' })).toBe('Keys: arrows move, Enter changes a cell, Ctrl+Enter opens the lead.');
		expect(keysShort({ editable: false, rowNoun: 'company' })).toBe('Keys: arrows move, Enter opens the company.');
	});
	it('is wanted the first three times, and never after it is put away', () => {
		expect(hintWanted(0, false)).toBe(true);
		expect(hintWanted(2, false)).toBe(true);
		expect(hintWanted(3, false)).toBe(false);
		expect(hintWanted(0, true)).toBe(false);
	});
});
