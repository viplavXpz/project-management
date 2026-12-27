import { describe, expect, it } from 'vitest';
import { nextWork, nowThings, type NowInput } from './now';
import { thingFacts, thingSentence, type Thing } from './things';

const today = '2026-12-18';
const ms = (id: string, name: string, over: object = {}) =>
	({ id, name, kind: 'internal', status: 'in_progress', planned_start: '2026-12-09', planned_end: '2026-12-16', dates_placeholder: false, assignees: [{ user_id: 'u1', name: 'Meera' }], tasks: [], ...over }) as never;
const row = (id: string, over: object = {}) => ({ id, ...over }) as never;
const thing = (kind: Thing['kind'], over: object = {}) => ({ kind, key: `${kind}:${JSON.stringify(over)}`, actions: [], ...over }) as Thing;
const input = (over: object = {}): NowInput => ({
	project: { id: 'p', name: 'Alpha' },
	needsYou: [],
	waiting: [],
	milestones: [],
	rows: [],
	delays: null,
	onHold: false,
	before: false,
	delivered: false,
	can: { edit: true, assign: true },
	...over
});
const late = { milestones: [ms('m1', 'Modelling')], rows: [row('m1', { overdue_days: 2 })] };

describe('Now', () => {
	it('a_late_internal_milestone_is_a_line_with_its_button', () => {
		const { rows, toDo } = nowThings(input(late));
		expect(toDo).toBe(1);
		expect(rows[0].actions).toEqual(['set_date']);
		expect(thingSentence(rows[0], today)).toBe('Modelling is 2 days late');
		expect(thingFacts(rows[0], today)).toEqual(['due Wed 16 Dec', 'Meera is on it']);
	});
	it('what_the_server_or_the_banner_says_already_is_not_said_again', () => {
		expect(nowThings(input({ ...late, needsYou: [thing('late_work', { milestone_id: 'm1' })] })).rows).toHaveLength(1);
		const delays = { can_move: true, can_keep: true, suggestions: [{ cause: 'studio_late', subject: 'x', milestone_id: 'm1' }, { cause: 'client_late', subject: 'v1', milestone_id: 'm2' }] };
		const said = nowThings(input({ ...late, delays, needsYou: [thing('late_work', { milestone_id: 'm1' }), thing('client_late', { version_id: 'v1' })], waiting: [thing('review', { version_id: 'v1' }), thing('review', { version_id: 'v2' })] }));
		expect(said.rows.map((t) => t.version_id)).toEqual(['v2']);
		expect(said.toDo).toBe(0);
	});
	it('a_late_row_goes_only_when_the_reader_can_act_on_the_banner', () => {
		const suggestions = [{ cause: 'studio_late', subject: 'x', milestone_id: 'm1' }];
		const lateRow = { ...late, needsYou: [thing('late_work', { milestone_id: 'm1' })] };
		// A colleague may keep the dates: the banner has her button, so the row is not said twice.
		expect(nowThings(input({ ...lateRow, delays: { can_move: false, can_keep: true, suggestions } })).rows).toEqual([]);
		// No button on the banner (archived, a preview, or neither power): the late row stays.
		expect(nowThings(input({ ...lateRow, delays: { can_move: true, can_keep: true, suggestions }, readOnly: true })).rows.map((t) => t.kind)).toEqual(['late_work']);
		expect(nowThings(input({ ...lateRow, delays: { can_move: false, can_keep: false, suggestions } })).rows.map((t) => t.kind)).toEqual(['late_work']);
	});
	it('on_hold_nothing_is_late', () => {
		const { rows } = nowThings(input({ ...late, onHold: true, needsYou: [thing('late_work', { milestone_id: 'm1' }), thing('unassigned_feedback', { overdue_days: 4, due_on: '2026-12-14' })], waiting: [thing('review', { overdue_days: 2, urgency: {}, due_on: '2026-12-16' })] }));
		expect(rows.map((t) => [t.kind, t.overdue_days, t.urgency, t.due_on])).toEqual([
			['unassigned_feedback', null, null, null],
			['review', null, null, null]
		]);
	});
	it('nobody_on_a_few_is_a_line_each_and_on_many_one_line', () => {
		const empty = (n: number) => Array.from({ length: n }, (_, i) => ms(`m${i}`, `Step ${i + 1}`, { assignees: [] }));
		expect(nowThings(input({ milestones: empty(2) })).rows.map((t) => thingSentence(t, today))).toEqual(['Step 1 has nobody on it', 'Step 2 has nobody on it']);
		const { rows } = nowThings(input({ milestones: empty(5) }));
		expect(rows).toHaveLength(1);
		expect(thingSentence(rows[0], today)).toBe('5 milestones have nobody on them');
		expect(thingFacts(rows[0], today)).toEqual(['Step 1, Step 2, Step 3 and 2 more']);
		// Before the plan goes out its own list says it.
		expect(nowThings(input({ milestones: empty(2), before: true, needsYou: [thing('nobody_on_it', { milestone_id: 'm0' })] })).rows).toEqual([]);
	});
	it('a_reader_who_can_do_nothing_about_it_and_a_delivered_project_have_no_such_lines', () => {
		expect(nowThings(input({ ...late, can: { edit: false, assign: false } })).rows).toEqual([]);
		expect(nowThings(input({ ...late, delivered: true, needsYou: [thing('delivered_archive')] })).rows).toEqual([]);
		// More work after the delivery (its plan is open again) is work like any other.
		expect(nowThings(input({ ...late, delivered: true, before: true })).rows).toHaveLength(1);
	});
	it('the_waiting_row_that_puts_the_delivery_at_risk_comes_first_and_once', () => {
		const risky = thing('decide_date_change', { request_id: 'r' });
		const { rows, toDo } = nowThings(input({ needsYou: [thing('extra_round')], waiting: [thing('confirm_plan'), risky], risky }));
		expect(rows.map((t) => t.kind)).toEqual(['decide_date_change', 'extra_round', 'confirm_plan']);
		expect(toDo).toBe(2);
	});
});

describe("a freelancer's next work", () => {
	it('is_her_own_task_or_milestone_never_someone_elses', () => {
		const list = [
			ms('m1', 'Modelling'),
			ms('m2', 'Animation', { planned_start: '2026-12-21', tasks: [{ name: 'Rig', assignee: { user_id: 'u2' }, status: 'not_started', planned_start: '2026-12-21', planned_end: '2026-12-23' }, { name: 'Hero turn', assignee: { user_id: 'me' }, status: 'not_started', planned_start: '2026-12-24', planned_end: '2026-12-30' }] }),
			ms('m3', 'Grade', { planned_start: '2027-01-04', assignees: [{ user_id: 'me', name: 'Kavya' }] })
		];
		expect(nextWork(list, 'me')).toEqual({ milestoneId: 'm2', milestone: 'Animation', task: 'Hero turn', start: '2026-12-24', end: '2026-12-30' });
		expect(nextWork([list[2]], 'me')).toMatchObject({ milestone: 'Grade', task: null });
		expect(nextWork([list[0]], 'me')).toBe(null);
	});
});
