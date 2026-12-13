import { describe, expect, it } from 'vitest';
import { gridKey } from '../keys';
import { CellSelection } from './selection.svelte';

function table(rows = 5, cols = 4, canEdit: (c: { row: number; col: number }) => boolean = () => true) {
	const s = new CellSelection(canEdit);
	s.setSize(rows, cols);
	s.select(0, 0);
	return s;
}
const press = (s: CellSelection, key: string, shiftKey = false) => {
	const action = s.editing ? null : gridKey({ key, shiftKey }, { editing: s.editing, editable: s.editable });
	return action ? s.apply(action) : null;
};

describe('CellSelection', () => {
	it('moves with the arrows and stays at the edges', () => {
		const s = table();
		press(s, 'ArrowDown');
		press(s, 'ArrowRight');
		expect(s.active).toEqual({ row: 1, col: 1 });
		press(s, 'ArrowUp');
		expect(press(s, 'ArrowUp')).toBeNull();
		expect(s.active).toEqual({ row: 0, col: 1 });
		for (let i = 0; i < 10; i++) press(s, 'ArrowRight');
		expect(s.active).toEqual({ row: 0, col: 3 });
	});

	it('jumps to the ends of the row and the table, and pages', () => {
		const s = table(30, 4);
		s.apply({ type: 'jump', to: 'rowEnd' });
		expect(s.active).toEqual({ row: 0, col: 3 });
		s.apply({ type: 'jump', to: 'bottom' });
		expect(s.active).toEqual({ row: 29, col: 3 });
		s.apply({ type: 'jump', to: 'rowStart' });
		s.apply({ type: 'page', rows: -10 });
		expect(s.active).toEqual({ row: 19, col: 0 });
		s.apply({ type: 'jump', to: 'top' });
		expect(s.active?.row).toBe(0);
	});

	it('Enter, F2 or typing starts the editor on an editable cell, with the typed character', () => {
		const s = table();
		expect(press(s, 'Enter')).toEqual({ type: 'edit', typed: '' });
		expect(s.editing).toBe(true);
		s.finish('stay');
		expect(press(s, 'q')).toEqual({ type: 'edit', typed: 'q' });
		expect(s.typed).toBe('q');
	});

	it('does not edit a cell that cannot be edited: Enter opens the lead, typing does nothing', () => {
		const s = table(5, 4, (c) => c.col !== 0);
		expect(press(s, 'Enter')).toEqual({ type: 'open' });
		expect(press(s, 'F2')).toBeNull();
		expect(press(s, 'x')).toBeNull();
		expect(s.editing).toBe(false);
		expect(s.edit()).toBe(false);
	});

	it('Space asks to tick the row', () => {
		expect(press(table(), ' ')).toEqual({ type: 'tick' });
	});

	it('a save moves down on Enter and right on Tab, and stays at an edge', () => {
		const s = table();
		s.edit();
		s.finish('down');
		expect(s.active).toEqual({ row: 1, col: 0 });
		expect(s.editing).toBe(false);
		s.edit();
		s.finish('right');
		expect(s.active).toEqual({ row: 1, col: 1 });
		s.select(4, 3);
		s.edit();
		s.finish('down');
		expect(s.active).toEqual({ row: 4, col: 3 });
	});

	it('Escape cancels the edit and keeps the cell', () => {
		const s = table();
		s.edit();
		expect(s.apply({ type: 'cancel' })).toEqual({ type: 'cancel' });
		expect(s.editing).toBe(false);
		expect(s.active).toEqual({ row: 0, col: 0 });
	});

	it('Tab at the last cell leaves the focus to the browser', () => {
		const s = table(2, 2);
		s.select(1, 1);
		expect(press(s, 'Tab')).toBeNull();
		expect(press(s, 'Tab', true)).toEqual({ type: 'moved' });
	});

	it('keeps the selection inside the table when it shrinks, and drops it when it empties', () => {
		const s = table(10, 6);
		s.select(8, 5);
		s.setSize(4, 3);
		expect(s.active).toEqual({ row: 3, col: 2 });
		expect(s.editing).toBe(false);
		s.setSize(0, 3);
		expect(s.active).toBeNull();
	});

	it('ignores a selection outside the table', () => {
		const s = table(2, 2);
		s.select(5, 0);
		expect(s.active).toEqual({ row: 0, col: 0 });
	});
});

describe('a refresh while a cell is selected or being edited', () => {
	const ids = (...x: string[]) => x;
	it('follows its lead to the new place and keeps the edit open', () => {
		const s = new CellSelection();
		s.setRows(ids('a', 'b', 'c', 'd'), 3);
		s.select(2, 1); // c
		s.edit('x');
		s.setRows(ids('z', 'a', 'b', 'c', 'd'), 3); // a new row arrived at the top
		expect(s.active).toEqual({ row: 3, col: 1 });
		expect(s.activeId).toBe('c');
		expect(s.editing).toBe(true);
		expect(s.typed).toBe('x');
	});
	it('cancels the edit, and never moves it to the lead now standing there, when its lead is gone', () => {
		const s = new CellSelection();
		s.setRows(ids('a', 'b', 'c'), 3);
		s.select(1, 0); // b
		s.edit('q');
		s.setRows(ids('a', 'c'), 3);
		expect(s.editing).toBe(false);
		expect(s.typed).toBe('');
		expect(s.active).toEqual({ row: 1, col: 0 });
		expect(s.activeId).toBe('c');
	});
	it('keeps the id in step with every move', () => {
		const s = new CellSelection();
		s.setRows(ids('a', 'b', 'c'), 2);
		s.select(0, 0);
		s.apply({ type: 'move', dir: 'down' });
		expect(s.activeId).toBe('b');
		s.apply({ type: 'jump', to: 'bottom' });
		expect(s.activeId).toBe('c');
	});
	it('drops the selection when the list empties', () => {
		const s = new CellSelection();
		s.setRows(ids('a'), 2);
		s.select(0, 0);
		s.setRows([], 2);
		expect(s.active).toBeNull();
		expect(s.activeId).toBeNull();
	});

	it('the same rows again write nothing (an effect that calls it cannot loop)', () => {
		const s = new CellSelection();
		s.setRows(['a', 'b', 'c'], 3);
		s.select(1, 2);
		const was = s.active;
		s.setRows(['a', 'b', 'c'], 3);
		expect(s.active).toBe(was);
		expect(s.activeId).toBe('b');
	});
});
