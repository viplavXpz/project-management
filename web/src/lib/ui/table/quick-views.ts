/**
 * "Quick views": ready-made starts offered in the view menu. Each opens the built-in view with one
 * filter on (so it shows as "changed" and can be kept as a view of the person's own). Only filters
 * that need no date from today, so they are right on any day. Pure.
 */
import type { ColumnDef } from './columns';
import type { View } from './view';

export interface QuickView {
	name: string;
	column: string;
	cond: string;
}

export const QUICK_VIEWS: readonly QuickView[] = [
	{ name: 'No next action set', column: 'follow_up', cond: 'empty' },
	{ name: 'Next action is late', column: 'follow_up', cond: 'late' }
];

/** The built-in view `base` with the quick view's one filter on and its name; null when the table has no such column. */
export function quickView<Row>(base: View, columns: ColumnDef<Row>[], q: QuickView): View | null {
	if (!columns.some((c) => c.id === q.column)) return null;
	return { ...base, name: q.name, filters: [{ column: q.column, cond: q.cond, values: [] }] };
}
