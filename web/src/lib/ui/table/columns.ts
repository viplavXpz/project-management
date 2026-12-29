/**
 * The columns of a `DataTable`: what a page declares for each one, and the small pure rules about
 * kinds, conditions and widths. Nothing here draws anything.
 *
 * A page gives the table every column a person may use (a rep's list has no Owner column, so the
 * page leaves it out); the person's own choice of columns, their order and widths live in the
 * view (`view.ts`).
 */
import type { Snippet } from 'svelte';
import type { Option } from '../types';

/** The kind of a column decides how it is sorted, filtered and edited. */
export type ColumnKind = 'text' | 'choice' | 'date' | 'number' | 'yes_no';

/** What a cell snippet is given. */
export interface CellContext<Row> {
	row: Row;
	column: ColumnDef<Row>;
	/** The row's value for this column (`column.value(row)`, else `row[column.id]`). */
	value: unknown;
}

/** What an `editor` snippet is given. It draws the editor INSIDE the cell and calls `save` or `cancel`. */
export interface EditorContext<Row> extends CellContext<Row> {
	/** The character that started the edit (typing into a selected cell), else ''. */
	typed: string;
	/** Save this value (any shape the column's `toPatch` and the page's `onedit` understand), then
	 *  move: Enter moves down, Tab right, and `'stay'` leaves the cell selected. */
	save: (value: unknown, move?: 'down' | 'right' | 'stay') => void;
	/** Leave without saving (Escape). */
	cancel: () => void;
}

export interface ColumnDef<Row = Record<string, unknown>> {
	/** Stable id: the address, the saved views and the server use it. */
	id: string;
	/** The heading, in plain words. */
	label: string;
	kind: ColumnKind;
	sortable: boolean;
	filterable: boolean;
	/** A person may change it in the cell. A preview, or a missing right, turns it off for the page. */
	editable: boolean;
	/** px. */
	width: number;
	minWidth: number;
	/** Cannot be hidden (Name). The table keeps it first. */
	alwaysShown?: boolean;
	/** What a person reads first (Name, Company): it takes the table's spare width and is the last
	 *  to give width up (`fitWidths`). */
	grow?: boolean;
	/** Only a filter can use it (Has email): listed in the filter editor, never a column of the table
	 *  nor in the Columns panel, and dropped from a view's columns. */
	filterOnly?: boolean;
	/** In the built-in view. The page's default view lists these. */
	defaultShown?: boolean;
	/** Text on the right (numbers). */
	align?: 'end';
	/** The row's key for this column when it is not `row[id]`. */
	field?: string;
	/** The row's value, when it is worked out. */
	value?: (row: Row) => unknown;
	/** The value as plain words: what a cell shows, what a screen reader reads, what a filter chip
	 *  and the editor start from. */
	text?: (row: Row) => string;
	/** Choice columns: the values a filter can tick and the cell's picker offers. */
	options?: Option[];
	/** Choice columns: the words for "no value" ("No country"), offered in a filter as `_none`. */
	emptyLabel?: string;
	/** Draws the cell's content. Default: the text. */
	cell?: Snippet<[CellContext<Row>]>;
	/** Draws the editor in place of the default one of the kind (Status, Owner, Company, Numbers). */
	editor?: Snippet<[EditorContext<Row>]>;
	/** What changes in the row, at once, when `value` is saved. Default `{ [field]: value }`. */
	toPatch?: (value: unknown, row: Row) => Partial<Row>;
	/** The new value in words, for the toast ("Call back"). Default: the option's label, else the text. */
	describe?: (value: unknown, row: Row) => string;
	/** A cell drawn in the warm colour ("late": an overdue follow-up). Text stays; colour is never the only sign (the words say it). */
	tone?: (row: Row) => 'late' | undefined;
	/** More about the cell, said on hover in place of its own words. */
	hint?: (row: Row) => string | undefined;
	/** What an empty cell says to a screen reader ("No follow-up"); sight sees a dash. Default "Empty". */
	emptyWord?: string;
	/** Not for sorting by the header alone: the page says why a greyed heading cannot. */
	reason?: string;
}

/** Filter conditions of each kind, in the order the editor lists them. The words are the person's. */
export const CONDITIONS: Record<ColumnKind, { id: string; label: string; needs: 0 | 1 | 2 | 'many' }[]> = {
	text: [
		{ id: 'contains', label: 'contains', needs: 1 },
		{ id: 'not_contains', label: 'does not contain', needs: 1 },
		{ id: 'empty', label: 'is empty', needs: 0 },
		{ id: 'not_empty', label: 'is not empty', needs: 0 }
	],
	choice: [
		{ id: 'any_of', label: 'is any of', needs: 'many' },
		{ id: 'none_of', label: 'is none of', needs: 'many' },
		{ id: 'empty', label: 'is empty', needs: 0 }
	],
	date: [
		{ id: 'today', label: 'today', needs: 0 },
		{ id: 'late', label: 'late', needs: 0 },
		{ id: 'next_7', label: 'in the next 7 days', needs: 0 },
		{ id: 'last_7', label: 'in the last 7 days', needs: 0 },
		{ id: 'last_30', label: 'in the last 30 days', needs: 0 },
		{ id: 'before', label: 'before', needs: 1 },
		{ id: 'after', label: 'after', needs: 1 },
		{ id: 'between', label: 'between', needs: 2 },
		{ id: 'empty', label: 'is empty', needs: 0 }
	],
	number: [
		{ id: 'eq', label: 'equals', needs: 1 },
		{ id: 'gte', label: 'is at least', needs: 1 },
		{ id: 'lte', label: 'is at most', needs: 1 },
		{ id: 'between', label: 'is between', needs: 2 }
	],
	yes_no: [
		{ id: 'yes', label: 'yes', needs: 0 },
		{ id: 'no', label: 'no', needs: 0 }
	]
};

export const conditionsFor = (kind: ColumnKind) => CONDITIONS[kind];

export function conditionOf(kind: ColumnKind, id: string) {
	return CONDITIONS[kind].find((c) => c.id === id);
}

/** Does this condition id belong to this kind? */
export const validCondition = (kind: ColumnKind, id: string): boolean => !!conditionOf(kind, id);

/** The number of values a condition takes (`many` for a choice: one or more). */
export function valuesNeeded(kind: ColumnKind, id: string): 0 | 1 | 2 | 'many' {
	return conditionOf(kind, id)?.needs ?? 0;
}

/** Are these values complete for the condition (so the filter can be applied)? */
export function valuesComplete(kind: ColumnKind, cond: string, values: string[]): boolean {
	const need = valuesNeeded(kind, cond);
	const filled = values.filter((v) => v.trim() !== '');
	if (need === 'many') return filled.length >= 1;
	return filled.length === need;
}

export const byId = <Row>(columns: ColumnDef<Row>[], id: string): ColumnDef<Row> | undefined =>
	columns.find((c) => c.id === id);

export const DEFAULT_ROW_HEIGHT = 44;
export const TICK_WIDTH = 44;
export const MAX_WIDTH = 640;

/** A width kept between the column's minimum and the largest a column may be. */
export function clampWidth(width: number, min: number, max = MAX_WIDTH): number {
	if (!Number.isFinite(width)) return min;
	return Math.min(max, Math.max(min, Math.round(width)));
}

/** A column one step wider or narrower (the menu's "Wider" and "Narrower", the handle's arrows). */
export function stepWidth(width: number, direction: 1 | -1, min: number, big = false): number {
	return clampWidth(width + direction * (big ? 64 : 16), min);
}

/** A column's key in a row (`field`, else the id). */
export const fieldOf = <Row>(c: ColumnDef<Row>): string => c.field ?? c.id;

/** The value of a column in a row. */
export function valueOf<Row>(c: ColumnDef<Row>, row: Row): unknown {
	return c.value ? c.value(row) : (row as Record<string, unknown>)[fieldOf(c)];
}

/** The value in plain words (a choice shows its label). Empty is ''. */
export function textOf<Row>(c: ColumnDef<Row>, row: Row): string {
	if (c.text) return c.text(row);
	const v = valueOf(c, row);
	if (v === null || v === undefined || v === '') return '';
	if (typeof v === 'boolean') return v ? 'Yes' : 'No';
	if (c.options) return c.options.find((o) => o.value === String(v))?.label ?? String(v);
	return String(v);
}

/** What a saved cell changes in the row. */
export function patchFor<Row>(c: ColumnDef<Row>, value: unknown, row: Row): Partial<Row> {
	return c.toPatch ? c.toPatch(value, row) : ({ [fieldOf(c)]: value } as Partial<Row>);
}

/** The same keys, read from the row as it is now: what a put-back or an undo writes. */
export function before<Row>(patch: Partial<Row>, row: Row): Partial<Row> {
	const out: Partial<Row> = {};
	for (const k of Object.keys(patch) as (keyof Row)[]) out[k] = row[k];
	return out;
}

/** The new value in words for the toast. */
export function describeValue<Row>(c: ColumnDef<Row>, value: unknown, row: Row): string {
	if (c.describe) return c.describe(value, row);
	if (value === null || value === undefined || value === '') return 'empty';
	if (typeof value === 'boolean') return value ? 'yes' : 'no';
	const hit = c.options?.find((o) => o.value === String(value));
	return hit?.label ?? String(value);
}

/** Order of the ids that are shown: the "always shown" columns first, then the person's order. */
export function shownIds<Row>(columns: ColumnDef<Row>[], ordered: string[]): string[] {
	const known = new Set(columns.filter((c) => !c.filterOnly).map((c) => c.id));
	const seen = new Set<string>();
	const out: string[] = [];
	for (const c of columns) if (c.alwaysShown && !c.filterOnly && !seen.has(c.id)) (seen.add(c.id), out.push(c.id));
	for (const id of ordered) if (known.has(id) && !seen.has(id)) (seen.add(id), out.push(id));
	return out;
}

/** Move one entry of a list by `delta` places (Columns list: Move up, Move down). Stays put at the ends. */
export function moveId(ids: string[], id: string, delta: number): string[] {
	const from = ids.indexOf(id);
	if (from < 0) return ids;
	const to = Math.min(ids.length - 1, Math.max(0, from + delta));
	if (to === from) return ids;
	const out = ids.slice();
	out.splice(from, 1);
	out.splice(to, 0, id);
	return out;
}

/** Move `id` to stand where `target` stands (a heading dropped on another). */
export function dropOn(ids: string[], id: string, target: string): string[] {
	const to = ids.indexOf(target);
	if (to < 0 || id === target) return ids;
	return moveId(ids, id, to - ids.indexOf(id));
}

/** The columns whose label holds what was typed, anywhere in it, whatever the case. All of them
 *  when nothing is typed. The search of the Columns panel and of a filter's Column list. */
export function matchColumns<C extends { label: string }>(columns: C[], typed: string): C[] {
	const q = typed.trim().toLowerCase();
	return q ? columns.filter((c) => c.label.toLowerCase().includes(q)) : columns;
}
