import { describe, expect, it } from 'vitest';
import type { StudioMilestone } from '$lib/project/types';
import { addRow, fromMilestones, isDirty, payloadOf, shownToClient } from './plan-table';

const m = (id: string, kind: string, over: object = {}): StudioMilestone =>
	({ id, name: id, kind, status: 'not_started', position: 0, planned_start: '2026-12-01', planned_end: '2026-12-04', dates_placeholder: false, assignees: [], tasks: [], ...over }) as unknown as StudioMilestone;
const plan = [m('a', 'internal'), m('b', 'review', { assignees: [{ user_id: 'u1', name: 'Arjun' }] }), m('c', 'delivery')];

describe('the plan table', () => {
	it('an_untouched_table_sends_the_order_only_and_is_not_dirty', () => {
		const rows = fromMilestones(plan);
		expect(isDirty(rows, [], plan)).toBe(false);
		expect(payloadOf(rows, [], plan)).toEqual({ rows: [{ id: 'a' }, { id: 'b' }, { id: 'c' }], remove: [] });
	});
	it('sends_only_what_changed_and_the_dates_it_showed', () => {
		const rows = fromMilestones(plan);
		rows[1].end = '2026-12-08';
		rows[1].people = [];
		rows[0].name = ' Model ';
		expect(payloadOf(rows, [], plan).rows).toEqual([
			{ id: 'a', name: 'Model' },
			{ id: 'b', planned_start: '2026-12-01', planned_end: '2026-12-08', expected: { planned_start: '2026-12-01', planned_end: '2026-12-04' }, user_ids: [] },
			{ id: 'c' }
		]);
	});
	it('template_dates_become_real_only_when_somebody_used_the_field', () => {
		const t = [m('a', 'review', { dates_placeholder: true })];
		const rows = fromMilestones(t);
		expect(isDirty(rows, [], t)).toBe(false);
		rows[0].touched = true;
		expect(payloadOf(rows, [], t).rows[0].planned_end).toBe('2026-12-04');
	});
	it('a_new_row_goes_before_the_final_delivery', () => {
		const rows = addRow(fromMilestones(plan));
		expect(rows.map((r) => r.kind)).toEqual(['internal', 'review', 'review', 'delivery']);
		expect(rows[2].start).toBe('2026-12-04');
		expect(addRow(fromMilestones([m('a', 'review')]))[1].kind).toBe('delivery');
	});
	it('knows_what_the_client_sees', () => {
		const rows = fromMilestones(plan);
		rows[0].name = 'Modelling';
		expect(shownToClient(rows, [], plan)).toEqual({ shown: false, joins: false });
		rows[1].people = ['u2'];
		expect(shownToClient(rows, [], plan).shown).toBe(false);
		rows[1].end = '2026-12-09';
		expect(shownToClient(rows, [], plan)).toEqual({ shown: true, joins: false });
		expect(shownToClient(fromMilestones(plan).filter((r) => r.id !== 'b'), ['b'], plan).joins).toBe(true);
		expect(shownToClient(addRow(fromMilestones(plan)), [], plan).joins).toBe(true);
	});
});

describe('pastAgreed', () => {
	it('is a question to the client only for a later day than the agreed one', async () => {
		const { pastAgreed } = await import('./plan-table');
		expect(pastAgreed('2026-12-12', '2026-12-05')).toBe(true);
		expect(pastAgreed('2026-12-05', '2026-12-05')).toBe(false);
		expect(pastAgreed('2026-12-01', '2026-12-05')).toBe(false);
		expect(pastAgreed('2026-12-12', null)).toBe(false);
		expect(pastAgreed('2026-12-12', undefined)).toBe(false);
	});
});
