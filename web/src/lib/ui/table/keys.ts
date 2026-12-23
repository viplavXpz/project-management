/**
 * The table's keyboard, as pure rules: a key (and whether a cell is being edited) becomes what
 * the table should do. The grid and the editors call it; nothing here touches the page.
 *
 * Selected cell: arrows move, Home/End go to the row's ends, Ctrl+Home/End to the first and last
 * row, PageUp/PageDown by ten rows, Enter or F2 or typing edits (Enter opens the lead when the
 * cell cannot be edited), Space ticks the row, Tab moves right (Shift+Tab left; at the ends the
 * focus leaves the table). Editing: Enter saves and moves down, Shift+Enter up, Tab right,
 * Shift+Tab left, Escape cancels.
 */
export interface KeyLike {
	key: string;
	shiftKey?: boolean;
	ctrlKey?: boolean;
	metaKey?: boolean;
	altKey?: boolean;
}

export type Direction = 'up' | 'down' | 'left' | 'right';

export type GridAction =
	| { type: 'move'; dir: Direction }
	| { type: 'jump'; to: 'rowStart' | 'rowEnd' | 'top' | 'bottom' }
	| { type: 'page'; rows: number }
	| { type: 'tab'; dir: 'left' | 'right' }
	| { type: 'edit'; typed: string }
	| { type: 'open' }
	| { type: 'tick' }
	| { type: 'save'; move: Direction }
	| { type: 'cancel' };

export const PAGE_ROWS = 10;

/** Is this key a character the person is typing (not a shortcut, not a named key)? */
export const isTyping = (e: KeyLike): boolean => e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey && e.key !== ' ';

export function gridKey(e: KeyLike, state: { editing: boolean; editable: boolean }): GridAction | null {
	if (state.editing) {
		if (e.key === 'Escape') return { type: 'cancel' };
		if (e.key === 'Enter') return { type: 'save', move: e.shiftKey ? 'up' : 'down' };
		if (e.key === 'Tab') return { type: 'save', move: e.shiftKey ? 'left' : 'right' };
		return null;
	}
	if (e.ctrlKey || e.metaKey || e.altKey) {
		if (!e.altKey && (e.ctrlKey || e.metaKey)) {
			if (e.key === 'Home') return { type: 'jump', to: 'top' };
			if (e.key === 'End') return { type: 'jump', to: 'bottom' };
		}
		return null;
	}
	switch (e.key) {
		case 'ArrowUp':
			return { type: 'move', dir: 'up' };
		case 'ArrowDown':
			return { type: 'move', dir: 'down' };
		case 'ArrowLeft':
			return { type: 'move', dir: 'left' };
		case 'ArrowRight':
			return { type: 'move', dir: 'right' };
		case 'Home':
			return { type: 'jump', to: 'rowStart' };
		case 'End':
			return { type: 'jump', to: 'rowEnd' };
		case 'PageUp':
			return { type: 'page', rows: -PAGE_ROWS };
		case 'PageDown':
			return { type: 'page', rows: PAGE_ROWS };
		case 'Tab':
			return { type: 'tab', dir: e.shiftKey ? 'left' : 'right' };
		case 'Enter':
			return state.editable ? { type: 'edit', typed: '' } : { type: 'open' };
		case 'F2':
			return state.editable ? { type: 'edit', typed: '' } : null;
		case ' ':
			return { type: 'tick' };
		default:
			return isTyping(e) && state.editable ? { type: 'edit', typed: e.key } : null;
	}
}

/** The keys a resize handle answers to: the width change in steps (16 px, 64 px with Shift). */
export function resizeKey(e: KeyLike): 1 | -1 | null {
	if (e.key === 'ArrowRight') return 1;
	if (e.key === 'ArrowLeft') return -1;
	return null;
}

/** The first times a person opens a table, this one line says how to use it (visible, under the toolbar). */
export const HINT_TIMES = 3;

export function keysLine(o: { editable: boolean; selectable: boolean; rowNoun: string; rowAction?: boolean }): string {
	const tick = o.selectable ? ' Space ticks the row.' : '';
	// Review 13.1: the row's own button (Today's Call) is a key, not a Tab stop.
	const act = o.rowAction ? ` Shift+Enter presses the ${o.rowNoun}'s button.` : '';
	return o.editable
		? `Click a cell to pick it. Enter changes it (or opens the ${o.rowNoun} when it cannot be changed), Ctrl+Enter opens the ${o.rowNoun}, arrows move.${tick}${act}`
		: `Arrows move. Enter or Ctrl+Enter opens the ${o.rowNoun}.${tick}${act}`;
}

/** The hint's one short line (UI audit, 23 Dec: the whole sentence took two lines and pushed the
 *  table down); the whole of `keysLine` is a press away. */
export function keysShort(o: { editable: boolean; rowNoun: string }): string {
	return o.editable ? `Keys: arrows move, Enter changes a cell, Ctrl+Enter opens the ${o.rowNoun}.` : `Keys: arrows move, Enter opens the ${o.rowNoun}.`;
}

/** Shown while it has been seen fewer than `HINT_TIMES` times and was not put away. */
export const hintWanted = (seen: number, dismissed: boolean): boolean => !dismissed && seen < HINT_TIMES;
