import { describe, expect, it } from 'vitest';
import { filtersTaken, mergeRows, moreNotes, rowsOf, todayQuery, type TodayRow } from './rows';
import { followUpText, reasonLine, renamed, renamedColumn, theirTime, whyNow } from './columns';

const item = (id: string, extra: Record<string, unknown> = {}) => ({
	person_id: id,
	name: `P ${id}`,
	company_name: 'Lumen',
	inside_hours: true,
	local_time: '11:20 am',
	reason: 'today',
	status: 'NEW',
	status_code: 'NL',
	status_label: 'New lead',
	...extra
});
const section = (key: string, label: string, ids: string[], total = ids.length) => ({ key, label, total, items: ids.map((i) => item(i)) });
const done = (id: string) => ({ person_id: id, name: `P ${id}`, at: '2026-12-13T08:00:00Z', status: 'CB', status_code: 'CB', status_label: 'Call back' });

describe('rowsOf', () => {
	const today = { sections: [section('due', 'Late and due', ['a']), section('timed', 'Call back at a set time', []), section('fresh', 'Fresh', ['b', 'c'])], done_today: [done('d'), done('b')] } as never;

	it('keeps the server order, one group per section that has somebody, Done today last', () => {
		const rows = rowsOf(today);
		expect(rows.map((r) => [r.id, r.section.label])).toEqual([
			['a', 'Priority'],
			['b', 'New leads'],
			['c', 'New leads'],
			['d', 'Done today']
		]);
	});
	it('shows a person once: listed and called today stays in their section', () => {
		expect(rowsOf(today).filter((r) => r.id === 'b')).toHaveLength(1);
		expect(rowsOf(today).find((r) => r.id === 'd')!.done).toBe(true);
	});
	it('a done row says what was set when the server gives no words', () => {
		expect(rowsOf(today).find((r) => r.id === 'd')!.reason).toBe('Call back');
	});
});

describe('mergeRows', () => {
	const row = (id: string, key: string, over: Partial<TodayRow> = {}) => ({ id, name: id, section: { key, label: key }, done: key === 'done', reason: '', ...over }) as TodayRow;
	it('keeps places, and a changed row the server dropped stays', () => {
		const prev = [row('a', 'due'), row('b', 'due'), row('c', 'fresh')];
		const fresh = [row('c', 'fresh', { name: 'C2' }), row('n', 'fresh')];
		const out = mergeRows(prev, fresh, new Set(['b']));
		expect(out.map((r) => r.id)).toEqual(['b', 'c', 'n']);
		expect(out.find((r) => r.id === 'c')!.name).toBe('C2');
	});
	it('a row that was called meanwhile moves to Done today; one still listed in another section stays put', () => {
		const prev = [row('a', 'due'), row('b', 'fresh')];
		const fresh = [row('a', 'done'), row('b', 'due')];
		const out = mergeRows(prev, fresh, new Set());
		expect(out.map((r) => [r.id, r.section.key])).toEqual([['b', 'fresh'], ['a', 'done']]);
	});
});

describe('the query', () => {
	it('sends filters, never a sort, and the rep whose day it is', () => {
		const q = todayQuery({ filters: [{ column: 'country', cond: 'any_of', values: ['IN'] }] }, 'r1');
		expect(q).toBe('f=country%3Aany_of%3AIN&rep_id=r1');
		expect(q).not.toContain('sort');
	});
	it('is empty without filters, so the page reads Today as it came', () => {
		expect(todayQuery({ filters: [] }, null)).toBe('');
	});
	it('an older server that does not say "filtered" does not take filters', () => {
		expect(filtersTaken({}, 1)).toBe(false);
		expect(filtersTaken({ filtered: true }, 1)).toBe(true);
		expect(filtersTaken({}, 0)).toBe(true);
	});
});

describe('notes and words', () => {
	it('says how many more a section has', () => {
		expect(moreNotes([{ key: 'fresh', label: 'Fresh', total: 240, items: new Array(100) }, { key: 'due', label: 'x', total: 2, items: [1, 2] }])).toEqual(['New leads: the first 100 of 240 are shown.']);
	});
	it('why now in the rep words', () => {
		expect(whyNow('attempt 3 of 4')).toBe('try 3 of 4');
		expect(whyNow('2 days late · covering for Asha')).toBe('2 days late · covering for Asha');
		expect(whyNow('new')).toBe('New lead');
	});
	it('the line under the name: the reason, the action and what it waits for; a new lead adds only what its status does not say', () => {
		const r = (reason: string, more: Record<string, unknown> = {}) => reasonLine({ reason, follow_up_action: null, waiting_for: null, replied_on: null, ...more });
		expect(r('2 days late')).toBe('2 days late');
		expect(r('15:30')).toBe('15:30');
		expect(r('attempt 2 of 5')).toBe('try 2 of 5');
		expect(r('today · covering for Asha')).toBe('Today · covering for Asha');
		// Under Priority "Today" only repeats the group; anything that adds something stays.
		const due = { section: { key: 'due' } };
		expect(r('today', due)).toBe('');
		expect(r('today · covering for Asha', due)).toBe('covering for Asha');
		expect(r('today', { ...due, follow_up_action: 'email' })).toBe('Email');
		expect(r('2 days late', due)).toBe('2 days late');
		expect(r('today', { follow_up_action: 'email' })).toBe('Today · Email');
		expect(r('Replied on WhatsApp 1 day ago', { replied_on: 'whatsapp', follow_up_action: 'email' })).toBe('Replied on WhatsApp 1 day ago');
		expect(r('new')).toBe('');
		expect(r('new · calls from 14:30 your time')).toBe('calls from 14:30 your time');
		expect(r('Called 14:10', { done: true })).toBe('Called 14:10');
	});
	it('a saved view that names Why now opens with Status, once', () => {
		expect(renamedColumn('why_now')).toBe('status');
		expect(renamedColumn('company')).toBe('company');
		const v = { name: 'Old', columns: [{ id: 'name' }, { id: 'why_now', width: 240 }, { id: 'last_note' }], sort: null, filters: [] };
		expect(renamed(v).columns).toEqual([{ id: 'name' }, { id: 'status', width: 240 }, { id: 'last_note' }]);
		expect(renamed({ ...v, columns: [{ id: 'status' }, { id: 'why_now' }] }).columns).toEqual([{ id: 'status' }]);
	});
	it('their time only when it is not the rep clock', () => {
		expect(theirTime({ local_time: '11:20 am', inside_hours: true }, '11:20 am')).toBe('');
		expect(theirTime({ local_time: '2:40 pm', inside_hours: false }, '11:20 am')).toBe('2:40 pm, outside working hours');
	});
	it('a follow-up day', () => {
		expect(followUpText('2026-12-14', '10:30:00')).toBe('Mon 14 Dec, 10:30');
		expect(followUpText(null)).toBe('');
	});
});

import { todayColumns } from './columns';

describe('todayColumns (People columns, Today defaults)', () => {
	const ctx = (seeAll: boolean) => ({ canSeeAll: seeAll, canMove: seeAll, editable: true, statuses: [], choices: {}, triesMax: () => null, today: () => '2026-12-13' });
	it('starts with Name, Company, Status, Last note (Job title and Their time are in Columns); nothing sorts', () => {
		const cols = todayColumns(ctx(false), () => '11:20 am');
		expect(cols.filter((c) => c.defaultShown).map((c) => c.id)).toEqual(['name', 'company', 'status', 'last_note']);
		expect(cols.some((c) => c.id === 'why_now')).toBe(false);
		expect(cols.some((c) => c.sortable)).toBe(false);
		const status = cols.find((c) => c.id === 'status')!;
		expect(status.text!({ status: 'FU', status_label: 'Fresh Unqualified Lead' } as never)).toBe('New lead');
		expect(status.text!({ status: 'CB', status_label: 'Call Back' } as never)).toBe('Call Back');
	});
	it('Status is editable; Owner and Booked by only for who sees every owner', () => {
		const rep = todayColumns(ctx(false), () => '');
		expect(rep.find((c) => c.id === 'status')!.editable).toBe(true);
		expect(rep.some((c) => c.id === 'owner' || c.id === 'booked_by')).toBe(false);
		for (const id of ['list', 'source', 'country']) expect(rep.some((c) => c.id === id)).toBe(true);
		const lead = todayColumns(ctx(true), () => '');
		expect(lead.some((c) => c.id === 'owner')).toBe(true);
		expect(lead.some((c) => c.id === 'booked_by')).toBe(true);
	});
});
