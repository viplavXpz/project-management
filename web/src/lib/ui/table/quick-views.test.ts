import { describe, expect, it } from 'vitest';
import type { ColumnDef } from './columns';
import { QUICK_VIEWS, quickView } from './quick-views';
import type { View } from './view';

const base: View = { name: 'All people', columns: [{ id: 'name' }, { id: 'follow_up' }], sort: { column: 'name', dir: 'asc' }, filters: [{ column: 'country', cond: 'any_of', values: ['IN'] }] };
const cols = [{ id: 'name' }, { id: 'follow_up' }] as ColumnDef<unknown>[];

describe('quick views', () => {
	it('offers the two that need no date from today', () => {
		expect(QUICK_VIEWS.map((q) => q.name)).toEqual(['No next action set', 'Next action is late']);
		expect(QUICK_VIEWS.map((q) => q.cond)).toEqual(['empty', 'late']);
	});
	it('opens the built-in view with only that filter on, keeping its columns and sort', () => {
		const v = quickView(base, cols, QUICK_VIEWS[0])!;
		expect(v.name).toBe('No next action set');
		expect(v.filters).toEqual([{ column: 'follow_up', cond: 'empty', values: [] }]);
		expect(v.columns).toEqual(base.columns);
		expect(v.sort).toEqual(base.sort);
	});
	it('does not change the view it starts from', () => {
		quickView(base, cols, QUICK_VIEWS[1]);
		expect(base.filters).toHaveLength(1);
		expect(base.name).toBe('All people');
	});
	it('offers nothing when the table has no such column', () => {
		expect(quickView(base, [{ id: 'name' }] as ColumnDef<unknown>[], QUICK_VIEWS[0])).toBeNull();
	});
});
