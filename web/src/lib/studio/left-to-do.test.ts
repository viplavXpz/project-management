import { describe, expect, it } from 'vitest';
import { beforeSent, unassigned, type BeforeInput } from './left-to-do';

const today = '2026-12-18';
const m = (over: object) =>
	({ id: 'm', name: 'Lighting', kind: 'internal', status: 'not_started', planned_start: '2027-01-06', planned_end: '2027-01-12', dates_placeholder: false, assignees: [{ user_id: 'a', name: 'Arjun' }], ...over }) as never;
const delivery = m({ id: 'd', name: 'Final delivery', kind: 'delivery', planned_end: '2027-01-22', assignees: [] });
const all = { edit: true, assign: true, invite: true, record: true };
const input = (over: Partial<BeforeInput> = {}): BeforeInput => ({
	milestones: [m({}), delivery],
	client: 'Kestrel Films',
	clientPeople: { people: [{ name: 'Riya Shah', status: 'invited' }], has_confirmer: true } as never,
	today,
	can: all,
	...over
});

describe('before the client sees the plan', () => {
	it('ticks_what_is_there', () => {
		expect(beforeSent(input()).map((i) => [i.title, i.done])).toEqual([
			['2 milestones, delivery Fri 22 Jan 2027', true],
			['Riya Shah is added', true]
		]);
	});
	it('names_who_is_missing_with_a_way_to_fix_it', () => {
		const items = beforeSent(input({ milestones: [m({ assignees: [] }), delivery], clientPeople: { people: [], has_confirmer: false } as never }));
		expect(items.slice(1)).toEqual([
			{ key: 'client', done: false, title: 'Nobody at Kestrel Films can sign in to confirm', fact: 'Add someone, or record their answer here when they agree', action: { kind: 'add_person', label: 'Add a person' } },
			{ key: 'people', done: false, title: 'Nobody is on Lighting', fact: 'Starts Wed 6 Jan 2027. You can send the plan without it', action: { kind: 'assign', label: 'Assign', milestoneId: 'm' } }
		]);
	});
	it('many_empty_milestones_are_one_line_and_lead_to_the_first', () => {
		const some = ['Look', 'Rig', 'Light', 'Comp', 'Grade'].map((name, i) => m({ id: `m${i}`, name, assignees: [] }));
		const item = beforeSent(input({ milestones: [...some, delivery] })).at(-1)!;
		expect(item.title).toBe('Nobody is on 5 milestones');
		expect(item.fact).toBe('Look, Rig, Light and 2 more. You can send the plan without it');
		expect(item.action?.milestoneId).toBe('m0');
	});
	it('a_plan_with_no_delivery_or_template_dates_cannot_go_and_says_so', () => {
		expect(beforeSent(input({ milestones: [] }))[0]).toMatchObject({ title: 'No milestones yet', done: false });
		expect(beforeSent(input({ milestones: [m({})] }))[0]).toMatchObject({ title: 'The plan has no final delivery', action: { kind: 'add_milestone' } });
		const dated = beforeSent(input({ milestones: [m({ kind: 'review', dates_placeholder: true }), delivery] }));
		expect(dated[1]).toMatchObject({ key: 'dates', title: 'Lighting still has template dates', action: { kind: 'set_dates', milestoneId: 'm' } });
	});
	it('offers_only_what_this_person_may_do_and_says_nothing_of_people_they_may_not_see', () => {
		const items = beforeSent(input({ milestones: [m({ assignees: [] }), delivery], clientPeople: null, can: { edit: false, assign: false, invite: false, record: false } }));
		expect(items.map((i) => i.key)).toEqual(['milestones', 'people']);
		expect(items.every((i) => !i.action)).toBe(true);
	});
	it('the_delivery_a_finished_milestone_and_one_with_a_task_in_hand_need_nobody', () => {
		expect(unassigned([delivery, m({ status: 'done', assignees: [] }), m({ assignees: [], tasks: [{ assignee: { user_id: 'a' } }] })] as never[])).toEqual([]);
	});
});
