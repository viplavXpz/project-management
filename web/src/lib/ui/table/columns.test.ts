import { describe, expect, it } from 'vitest';
import {
	type ColumnDef,
	matchColumns,
	before,
	clampWidth,
	conditionsFor,
	describeValue,
	dropOn,
	moveId,
	patchFor,
	shownIds,
	stepWidth,
	textOf,
	validCondition,
	valuesComplete,
	valuesNeeded
} from './columns';

type Row = { id: string; name: string; status: string; tries: number | null; dnc: boolean };
const col = (over: Partial<ColumnDef<Row>> & { id: string }): ColumnDef<Row> => ({
	label: over.id,
	kind: 'text',
	sortable: true,
	filterable: true,
	editable: true,
	width: 160,
	minWidth: 80,
	...over
});
const columns = [
	col({ id: 'name', alwaysShown: true }),
	col({ id: 'status', kind: 'choice', options: [{ value: 'call_back', label: 'Call back' }] }),
	col({ id: 'tries', kind: 'number', align: 'end' }),
	col({ id: 'dnc', kind: 'yes_no' })
];

describe('conditions by kind', () => {
	it('lists the spec conditions for each kind', () => {
		expect(conditionsFor('text').map((c) => c.id)).toEqual(['contains', 'not_contains', 'empty', 'not_empty']);
		expect(conditionsFor('choice').map((c) => c.id)).toEqual(['any_of', 'none_of', 'empty']);
		expect(conditionsFor('number').map((c) => c.id)).toEqual(['eq', 'gte', 'lte', 'between']);
		expect(conditionsFor('yes_no').map((c) => c.id)).toEqual(['yes', 'no']);
		expect(conditionsFor('date').map((c) => c.id)).toContain('between');
	});
	it('knows which condition belongs to which kind', () => {
		expect(validCondition('text', 'contains')).toBe(true);
		expect(validCondition('text', 'between')).toBe(false);
		expect(validCondition('yes_no', 'any_of')).toBe(false);
	});
	it('says how many values a condition takes and when they are complete', () => {
		expect(valuesNeeded('date', 'between')).toBe(2);
		expect(valuesNeeded('text', 'empty')).toBe(0);
		expect(valuesComplete('text', 'empty', [])).toBe(true);
		expect(valuesComplete('text', 'contains', [' '])).toBe(false);
		expect(valuesComplete('number', 'between', ['1'])).toBe(false);
		expect(valuesComplete('number', 'between', ['1', '5'])).toBe(true);
		expect(valuesComplete('choice', 'any_of', [])).toBe(false);
		expect(valuesComplete('choice', 'any_of', ['a', 'b'])).toBe(true);
	});
});

describe('widths', () => {
	it('keeps a width between the minimum and the largest', () => {
		expect(clampWidth(20, 80)).toBe(80);
		expect(clampWidth(5000, 80)).toBe(640);
		expect(clampWidth(Number.NaN, 80)).toBe(80);
		expect(clampWidth(123.4, 80)).toBe(123);
	});
	it('steps by 16, or 64 with the big step, never under the minimum', () => {
		expect(stepWidth(160, 1, 80)).toBe(176);
		expect(stepWidth(160, -1, 80, true)).toBe(96);
		expect(stepWidth(90, -1, 80, true)).toBe(80);
	});
});

describe('order', () => {
	it('puts always-shown columns first and drops unknown ids', () => {
		expect(shownIds(columns, ['tries', 'ghost', 'name', 'status'])).toEqual(['name', 'tries', 'status']);
	});
	it('moves one up or down and stays put at the ends', () => {
		expect(moveId(['a', 'b', 'c'], 'c', -1)).toEqual(['a', 'c', 'b']);
		expect(moveId(['a', 'b', 'c'], 'a', -1)).toEqual(['a', 'b', 'c']);
		expect(moveId(['a', 'b', 'c'], 'c', 1)).toEqual(['a', 'b', 'c']);
		expect(moveId(['a', 'b', 'c'], 'x', 1)).toEqual(['a', 'b', 'c']);
	});
	it('drops a heading where another stands', () => {
		expect(dropOn(['a', 'b', 'c', 'd'], 'a', 'c')).toEqual(['b', 'c', 'a', 'd']);
		expect(dropOn(['a', 'b', 'c', 'd'], 'd', 'b')).toEqual(['a', 'd', 'b', 'c']);
		expect(dropOn(['a', 'b'], 'a', 'a')).toEqual(['a', 'b']);
	});
});

describe('values and words', () => {
	const row: Row = { id: '1', name: 'Anita', status: 'call_back', tries: null, dnc: true };
	it('reads a choice as its label and a yes/no as Yes or No', () => {
		expect(textOf(columns[1], row)).toBe('Call back');
		expect(textOf(columns[3], row)).toBe('Yes');
		expect(textOf(columns[2], row)).toBe('');
	});
	it('describes a new value for the toast', () => {
		expect(describeValue(columns[1], 'call_back', row)).toBe('Call back');
		expect(describeValue(columns[0], '', row)).toBe('empty');
		expect(describeValue(columns[3], false, row)).toBe('no');
	});
	it('builds the patch and the values before it from the row as it is', () => {
		const c = col({ id: 'status', toPatch: (v) => ({ status: String(v), tries: 0 }) });
		const patch = patchFor(c, 'new_lead', row);
		expect(patch).toEqual({ status: 'new_lead', tries: 0 });
		expect(before(patch, row)).toEqual({ status: 'call_back', tries: null });
		expect(patchFor(columns[0], 'Anita R', row)).toEqual({ name: 'Anita R' });
	});
});

describe('matchColumns', () => {
	const cols = [{ label: 'Name' }, { label: 'Next action' }, { label: 'Last note' }];
	const labels = (typed: string) => matchColumns(cols, typed).map((c) => c.label);
	it('matches anywhere in the label, whatever the case', () => {
		expect(labels('NOTE')).toEqual(['Last note']);
		expect(labels(' act ')).toEqual(['Next action']);
		expect(labels('n')).toEqual(['Name', 'Next action', 'Last note']);
	});
	it('keeps every column when nothing is typed, and none when nothing matches', () => {
		expect(labels('  ')).toHaveLength(3);
		expect(labels('zz')).toEqual([]);
	});
});
