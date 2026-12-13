/**
 * Which cell of the table is selected, and whether it is being edited. The grid asks `apply()`
 * with the action `gridKey` made of a key; the answer says what the grid must also do (tick the
 * row, open the lead, start an editor). Rows and columns are counted from 0 over the rows and
 * columns on screen's model (not the virtual window).
 */
import type { Direction, GridAction } from '../keys';

export interface Cell {
	row: number;
	col: number;
}

export type Effect = { type: 'moved' } | { type: 'edit'; typed: string } | { type: 'tick' } | { type: 'open' } | { type: 'cancel' };

export class CellSelection {
	rows = $state(0);
	cols = $state(0);
	active = $state<Cell | null>(null);
	editing = $state(false);
	/** The character that started the edit. */
	typed = $state('');

	private canEdit: (cell: Cell) => boolean;

	constructor(canEdit: (cell: Cell) => boolean = () => true) {
		this.canEdit = canEdit;
	}

	/** The ids of the rows, in order: the selection and an open edit belong to a ROW, not to a place. */
	private ids: string[] = [];
	/** The row the selection is on (its id); an open editor is drawn on this row whatever its index. */
	activeId = $state<string | null>(null);

	/**
	 * The rows or columns changed (rows loaded, a refresh moved them, a column hidden). The
	 * selection follows its row to the row's new place; if the row is gone the edit is cancelled and
	 * the selection stays near where it was.
	 */
	setRows(ids: string[], cols: number): void {
		const was = this.active ? this.ids[this.active.row] : undefined;
		this.ids = ids;
		// Nothing is written that did not change: a write of the same value would still wake every
		// reader of the selection.
		if (this.rows !== ids.length) this.rows = ids.length;
		if (this.cols !== cols) this.cols = cols;
		if (!this.active) return;
		if (ids.length === 0 || cols === 0) {
			this.active = null;
			this.activeId = null;
			this.editing = false;
			return;
		}
		let row = was === undefined ? -1 : ids.indexOf(was);
		let col = Math.min(this.active.col, cols - 1);
		if (row < 0) {
			// The lead left the list: nothing may be saved into whoever stands there now.
			this.editing = false;
			this.typed = '';
			row = Math.min(this.active.row, ids.length - 1);
		} else if (col !== this.active.col) {
			this.editing = false;
		}
		if (row !== this.active.row || col !== this.active.col) this.active = { row, col };
		if (this.activeId !== ids[row]) this.activeId = ids[row];
	}

	/** The same, for a table of rows that have no identity (a test). */
	setSize(rows: number, cols: number): void {
		this.setRows(Array.from({ length: rows }, (_, i) => String(i)), cols);
	}

	select(row: number, col: number): void {
		if (row < 0 || col < 0 || row >= this.rows || col >= this.cols) return;
		if (this.active && this.active.row === row && this.active.col === col) return;
		this.active = { row, col };
		this.activeId = this.ids[row] ?? null;
		this.editing = false;
		this.typed = '';
	}

	get editable(): boolean {
		return !!this.active && this.canEdit(this.active);
	}

	/** Start editing the selected cell (a double click, or Enter, F2, typing). */
	edit(typed = ''): boolean {
		if (!this.active || !this.canEdit(this.active)) return false;
		this.editing = true;
		this.typed = typed;
		return true;
	}

	/** Leave the editor (saved or cancelled) and, for a save, step to the next cell. */
	finish(move: Direction | 'stay'): void {
		this.editing = false;
		this.typed = '';
		if (move !== 'stay') this.step(move);
	}

	/** One cell in a direction; at an edge it stays. Returns whether it moved. */
	step(dir: Direction): boolean {
		if (!this.active) return false;
		const { row, col } = this.active;
		const next = dir === 'up' ? { row: row - 1, col } : dir === 'down' ? { row: row + 1, col } : dir === 'left' ? { row, col: col - 1 } : { row, col: col + 1 };
		if (next.row < 0 || next.col < 0 || next.row >= this.rows || next.col >= this.cols) return false;
		this.active = next;
		this.activeId = this.ids[next.row] ?? null;
		return true;
	}

	/** Apply a key action while no editor is open. */
	apply(action: GridAction): Effect | null {
		if (!this.active) return null;
		switch (action.type) {
			case 'move':
				return this.step(action.dir) ? { type: 'moved' } : null;
			case 'tab':
				// At the ends the focus is left to the browser, so Tab can leave the table.
				return this.step(action.dir) ? { type: 'moved' } : null;
			case 'jump': {
				const { row, col } = this.active;
				const to =
					action.to === 'rowStart' ? { row, col: 0 } : action.to === 'rowEnd' ? { row, col: this.cols - 1 } : action.to === 'top' ? { row: 0, col } : { row: this.rows - 1, col };
				if (to.row === row && to.col === col) return null;
				this.active = to;
				this.activeId = this.ids[to.row] ?? null;
				return { type: 'moved' };
			}
			case 'page': {
				const row = Math.min(this.rows - 1, Math.max(0, this.active.row + action.rows));
				if (row === this.active.row) return null;
				this.active = { row, col: this.active.col };
				this.activeId = this.ids[row] ?? null;
				return { type: 'moved' };
			}
			case 'edit':
				return this.edit(action.typed) ? { type: 'edit', typed: action.typed } : null;
			case 'tick':
				return { type: 'tick' };
			case 'open':
				return { type: 'open' };
			case 'cancel':
				this.editing = false;
				this.typed = '';
				return { type: 'cancel' };
			case 'save':
				return null;
		}
	}
}
