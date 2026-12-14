import { describe, expect, it } from 'vitest';
import type { ColumnDef } from './columns';
import {
	type View,
	builtIn,
	clean,
	describeFilter,
	describeSort,
	filtersOn,
	fromAddress,
	hideColumn,
	merge,
	nextSort,
	parseFilterToken,
	putFilter,
	removeFilter,
	reorder,
	resize,
	sameView,
	toAddress,
	widthsOf
} from './view';

type Row = { id: string };
const col = (over: Partial<ColumnDef<Row>> & { id: string }): ColumnDef<Row> => ({
	label: over.id[0].toUpperCase() + over.id.slice(1),
	kind: 'text',
	sortable: true,
	filterable: true,
	editable: false,
	width: 160,
	minWidth: 80,
	...over
});
const columns: ColumnDef<Row>[] = [
	col({ id: 'name', label: 'Name', alwaysShown: true, defaultShown: true }),
	col({ id: 'country', label: 'Country', kind: 'choice', defaultShown: true, options: [{ value: 'IN', label: 'India' }, { value: 'AE', label: 'UAE' }] }),
	col({ id: 'follow_up', label: 'Follow-up', kind: 'date' }),
	col({ id: 'tries', label: 'Tries', kind: 'number' }),
	col({ id: 'note', label: 'Last note', sortable: false, filterable: false })
];

describe('the address form', () => {
	it('writes the sort and each filter as the contract says', () => {
		const v: View = {
			name: 'x',
			columns: [],
			sort: { column: 'follow_up', dir: 'asc' },
			filters: [
				{ column: 'country', cond: 'any_of', values: ['IN', 'AE'] },
				{ column: 'follow_up', cond: 'late', values: [] }
			]
		};
		const p = toAddress(v);
		expect(p.get('sort')).toBe('follow_up:asc');
		expect(p.getAll('f')).toEqual(['country:any_of:IN,AE', 'follow_up:late']);
		expect(p.toString()).toBe('sort=follow_up%3Aasc&f=country%3Aany_of%3AIN%2CAE&f=follow_up%3Alate');
	});
	it('reads it back, including values with commas and colons', () => {
		const f = { column: 'name', cond: 'contains', values: ['a,b:c%d'] };
		const p = toAddress({ sort: null, filters: [f] });
		expect(fromAddress(new URLSearchParams(p.toString())).filters).toEqual([f]);
	});
	it('says nothing where the address says nothing, and skips unreadable tokens', () => {
		expect(fromAddress(new URLSearchParams(''))).toEqual({ sort: undefined, filters: undefined });
		const a = fromAddress(new URLSearchParams('sort=bad&f=junk&f=country:any_of:IN'));
		expect(a.sort).toBeUndefined();
		expect(a.filters).toEqual([{ column: 'country', cond: 'any_of', values: ['IN'] }]);
		expect(parseFilterToken('a:b:c:d')).toBeNull();
	});
});

describe('merge: saved, built-in and link', () => {
	const base = builtIn('All people', columns);
	const saved: View = { name: 'Mine', columns: [{ id: 'name' }, { id: 'tries', width: 100 }], sort: { column: 'tries', dir: 'desc' }, filters: [] };
	it('starts from the built-in view when nothing is saved', () => {
		const { view, fromLink } = merge(base, null, null);
		expect(view.columns.map((c) => c.id)).toEqual(['name', 'country']);
		expect(fromLink).toBe(false);
	});
	it('prefers the saved view', () => {
		expect(merge(base, saved, null).view.columns.map((c) => c.id)).toEqual(['name', 'tries']);
	});
	it("lets a link's sort and filters win for the visit and keeps the saved columns", () => {
		const link = fromAddress(new URLSearchParams('sort=follow_up:asc&f=country:any_of:IN'));
		const { view, fromLink } = merge(base, saved, link);
		expect(fromLink).toBe(true);
		expect(view.sort).toEqual({ column: 'follow_up', dir: 'asc' });
		expect(view.filters).toHaveLength(1);
		expect(view.columns.map((c) => c.id)).toEqual(['name', 'tries']);
	});
	it('a link with only a sort keeps the saved filters', () => {
		const withFilter = { ...saved, filters: [{ column: 'country', cond: 'any_of', values: ['IN'] }] };
		const { view } = merge(base, withFilter, fromAddress(new URLSearchParams('sort=name:asc')));
		expect(view.filters).toHaveLength(1);
		expect(view.sort?.column).toBe('name');
	});
	it('does not change the saved view it was given', () => {
		const copy = JSON.stringify(saved);
		const { view } = merge(base, saved, fromAddress(new URLSearchParams('f=country:any_of:IN')));
		view.columns.push({ id: 'zzz' });
		expect(JSON.stringify(saved)).toBe(copy);
	});
});

describe('clean: a saved view that names what is gone (Review focus 5)', () => {
	it('opens with an unknown column dropped, and says so', () => {
		const v: View = { name: 'Old', columns: [{ id: 'name' }, { id: 'fax' }, { id: 'tries' }], sort: null, filters: [] };
		const { view, dropped } = clean(v, columns);
		expect(view.columns.map((c) => c.id)).toEqual(['name', 'tries']);
		expect(dropped).toHaveLength(1);
		expect(dropped[0]).toContain('fax');
	});
	it('drops a sort and a filter on a column that no longer exists or cannot be sorted or filtered', () => {
		const v: View = {
			name: 'Old',
			columns: [{ id: 'name' }],
			sort: { column: 'fax', dir: 'asc' },
			filters: [
				{ column: 'fax', cond: 'contains', values: ['x'] },
				{ column: 'note', cond: 'contains', values: ['x'] }
			]
		};
		const { view, dropped } = clean(v, columns);
		expect(view.sort).toBeNull();
		expect(view.filters).toEqual([]);
		expect(dropped).toHaveLength(3);
		expect(clean({ ...v, sort: { column: 'note', dir: 'asc' }, filters: [] }, columns).view.sort).toBeNull();
	});
	it('drops a ticked choice that is gone but keeps the others', () => {
		const v: View = { name: 'Old', columns: [{ id: 'name' }], sort: null, filters: [{ column: 'country', cond: 'any_of', values: ['IN', 'XX'] }] };
		const { view, dropped } = clean(v, columns);
		expect(view.filters).toEqual([{ column: 'country', cond: 'any_of', values: ['IN'] }]);
		expect(dropped).toHaveLength(1);
		expect(dropped[0]).toContain('Country');
	});
	it('drops a filter whose every choice is gone', () => {
		const v: View = { name: 'Old', columns: [{ id: 'name' }], sort: null, filters: [{ column: 'country', cond: 'any_of', values: ['XX'] }] };
		const { view, dropped } = clean(v, columns);
		expect(view.filters).toEqual([]);
		expect(dropped.length).toBeGreaterThanOrEqual(1);
	});
	it('drops a condition that does not suit the kind and a filter with no value', () => {
		const v: View = {
			name: 'Old',
			columns: [{ id: 'name' }],
			sort: null,
			filters: [
				{ column: 'tries', cond: 'contains', values: ['3'] },
				{ column: 'tries', cond: 'gte', values: [] }
			]
		};
		const { view, dropped } = clean(v, columns);
		expect(view.filters).toEqual([]);
		expect(dropped).toHaveLength(2);
	});
	it('keeps a valueless condition (late, is empty) and says nothing', () => {
		const v: View = { name: 'ok', columns: [{ id: 'name' }], sort: { column: 'name', dir: 'asc' }, filters: [{ column: 'follow_up', cond: 'late', values: [] }] };
		const r = clean(v, columns);
		expect(r.view.filters).toHaveLength(1);
		expect(r.dropped).toEqual([]);
	});
	it('puts the always-shown column back first and keeps widths inside their limits', () => {
		const v: View = { name: 'x', columns: [{ id: 'tries', width: 10 }, { id: 'country', width: 9000 }], sort: null, filters: [] };
		const { view } = clean(v, columns);
		expect(view.columns.map((c) => c.id)).toEqual(['name', 'tries', 'country']);
		expect(view.columns[1].width).toBe(80);
		expect(view.columns[2].width).toBe(640);
	});
	it('leaves the view it was given alone', () => {
		const v: View = { name: 'Old', columns: [{ id: 'fax' }], sort: null, filters: [] };
		clean(v, columns);
		expect(v.columns).toEqual([{ id: 'fax' }]);
	});
});

describe('editing a view', () => {
	const base = builtIn('All', columns);
	it('hides a column but never the always-shown one', () => {
		expect(hideColumn(base, 'country', columns).columns.map((c) => c.id)).toEqual(['name']);
		expect(hideColumn(base, 'name', columns)).toBe(base);
	});
	it('reorders and resizes inside the limits', () => {
		expect(reorder(base, ['country', 'name']).columns.map((c) => c.id)).toEqual(['country', 'name']);
		expect(resize(base, 'country', 20, columns).columns[1].width).toBe(80);
		expect(widthsOf(resize(base, 'country', 300, columns), columns)).toEqual({ name: 160, country: 300 });
	});
	it('sorts up, down, off, and starts at up on another column', () => {
		const a = nextSort(null, 'tries');
		expect(a).toEqual({ column: 'tries', dir: 'asc' });
		const d = nextSort(a, 'tries');
		expect(d).toEqual({ column: 'tries', dir: 'desc' });
		expect(nextSort(d, 'tries')).toBeNull();
		expect(nextSort(d, 'name')).toEqual({ column: 'name', dir: 'asc' });
	});
	it('adds, replaces and removes a filter', () => {
		const f1 = { column: 'country', cond: 'any_of', values: ['IN'] };
		const f2 = { column: 'tries', cond: 'gte', values: ['3'] };
		let v = putFilter(base, f1);
		v = putFilter(v, f2);
		expect(v.filters).toHaveLength(2);
		v = putFilter(v, { ...f1, values: ['AE'] }, 0);
		expect(v.filters[0].values).toEqual(['AE']);
		expect(removeFilter(v, 0).filters).toEqual([f2]);
	});
	it('tells a changed view from the saved one', () => {
		expect(sameView(base, { ...base, name: 'renamed' })).toBe(true);
		expect(sameView(base, hideColumn(base, 'country', columns))).toBe(false);
		expect(sameView(base, resize(base, 'country', 300, columns))).toBe(false);
	});
});

describe('words', () => {
	it('counts filters', () => {
		expect(filtersOn(0)).toBe('No filters on');
		expect(filtersOn(1)).toBe('1 filter on');
		expect(filtersOn(2)).toBe('2 filters on');
	});
	it('describes a chip', () => {
		expect(describeFilter({ column: 'country', cond: 'any_of', values: ['IN', 'AE'] }, columns)).toBe('Country: India, UAE');
		expect(describeFilter({ column: 'follow_up', cond: 'late', values: [] }, columns)).toBe('Follow-up: late');
		expect(describeFilter({ column: 'tries', cond: 'gte', values: ['3'] }, columns)).toBe('Tries is at least 3');
		expect(describeFilter({ column: 'name', cond: 'contains', values: ['ann'] }, columns)).toBe('Name contains "ann"');
		expect(describeFilter({ column: 'tries', cond: 'between', values: ['2', '5'] }, columns)).toBe('Tries is between 2 and 5');
	});
});

describe('the stored document', () => {
	it('round-trips a view through the contract document', async () => {
		const { toDocument, fromDocument } = await import('./view');
		const v: View = {
			name: 'Dubai',
			columns: [{ id: 'name', width: 220 }, { id: 'country' }],
			sort: { column: 'follow_up', dir: 'asc' },
			filters: [{ column: 'country', cond: 'any_of', values: ['IN', '_none'] }, { column: 'name', cond: 'contains', values: ['a,b'] }]
		};
		const doc = toDocument(v);
		expect(doc.sort).toBe('follow_up:asc');
		expect(doc.filters).toEqual(['country:any_of:IN,_none', 'name:contains:a%2Cb']);
		expect(fromDocument('Dubai', doc)).toEqual(v);
	});
	it('keeps "no country" (_none) in a choice filter when the column offers it', () => {
		const cols = [col({ id: 'name', alwaysShown: true }), col({ id: 'country', kind: 'choice', emptyLabel: 'No country', options: [{ value: 'IN', label: 'India' }] })];
		const v: View = { name: 'x', columns: [{ id: 'name' }], sort: null, filters: [{ column: 'country', cond: 'any_of', values: ['IN', '_none'] }] };
		expect(clean(v, cols).view.filters[0].values).toEqual(['IN', '_none']);
		expect(describeFilter(v.filters[0], cols)).toBe('Country: India, No country');
	});
	it('reads a raw comma in a hand-written text filter as one value', () => {
		const v: View = { name: 'x', columns: [{ id: 'name' }], sort: null, filters: [{ column: 'name', cond: 'contains', values: ['a', 'b'] }] };
		expect(clean(v, columns).view.filters[0].values).toEqual(['a,b']);
	});
});

describe('filter-only columns', () => {
	const cols = [...columns, col({ id: 'has_email', label: 'Has email', kind: 'yes_no', sortable: false, filterOnly: true })];
	it('are never in the built-in view and are dropped from a saved view, but can be filtered on', async () => {
		const { shownIds } = await import('./columns');
		expect(builtIn('x', cols).columns.map((c) => c.id)).not.toContain('has_email');
		expect(shownIds(cols, ['name', 'has_email'])).toEqual(['name']);
		const v: View = { name: 'x', columns: [{ id: 'name' }, { id: 'has_email' }], sort: null, filters: [{ column: 'has_email', cond: 'yes', values: [] }] };
		const r = clean(v, cols);
		expect(r.view.columns.map((c) => c.id)).toEqual(['name']);
		expect(r.view.filters).toHaveLength(1);
	});
});

describe('clean: older API and links', () => {
	const noOptions = [col({ id: 'name', alwaysShown: true }), col({ id: 'owner', kind: 'choice', options: [] })];
	it('keeps ticked values when the column has no options yet (an older API)', () => {
		const v: View = { name: 'x', columns: [{ id: 'name' }], sort: null, filters: [{ column: 'owner', cond: 'any_of', values: ['u1'] }] };
		const r = clean(v, noOptions);
		expect(r.view.filters[0].values).toEqual(['u1']);
		expect(r.dropped).toEqual([]);
	});
	it("keeps a link's value that is not offered (it matches nobody, the chip reads the code)", () => {
		const f = { column: 'country', cond: 'any_of', values: ['XX'] };
		const v: View = { name: 'x', columns: [{ id: 'name' }], sort: null, filters: [f] };
		expect(clean(v, columns, (g) => g.column === 'country').view.filters).toEqual([f]);
		expect(clean(v, columns).view.filters).toEqual([]);
		expect(describeFilter(f, columns)).toBe('Country: XX');
	});
	it('an unreadable link sort or filter says nothing, so the saved one stays', () => {
		expect(fromAddress(new URLSearchParams('sort=nope&f=junk'))).toEqual({ sort: undefined, filters: undefined });
		const saved: View = { name: 's', columns: [{ id: 'name' }], sort: { column: 'tries', dir: 'desc' }, filters: [] };
		expect(merge(builtIn('b', columns), saved, fromAddress(new URLSearchParams('sort=nope'))).view.sort).toEqual({ column: 'tries', dir: 'desc' });
	});

	it('describeSort says by what and which way, in the words of the column kind', () => {
		expect(describeSort({ column: 'follow_up', dir: 'asc' }, columns)).toBe('Sorted by Follow-up, earliest first');
		expect(describeSort({ column: 'follow_up', dir: 'desc' }, columns)).toBe('Sorted by Follow-up, latest first');
		expect(describeSort({ column: 'tries', dir: 'asc' }, columns)).toBe('Sorted by Tries, lowest first');
		expect(describeSort({ column: 'tries', dir: 'desc' }, columns)).toBe('Sorted by Tries, highest first');
		expect(describeSort({ column: 'name', dir: 'asc' }, columns)).toBe('Sorted by Name, A to Z');
		expect(describeSort({ column: 'name', dir: 'desc' }, columns)).toBe('Sorted by Name, Z to A');
	});
	it('describeSort names a column that is gone by its id rather than saying nothing', () => {
		expect(describeSort({ column: 'old_column', dir: 'asc' }, columns)).toBe('Sorted by old_column, A to Z');
	});
});
