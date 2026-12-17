import { describe, expect, it } from 'vitest';
import { leftToDo, leftToDoLine } from './left-to-do';

const m = (name: string, extra: Record<string, unknown> = {}) => ({ name, kind: 'internal', status: 'not_started', assignees: [], tasks: [], ...extra });

describe('left to do on a new project', () => {
	it('names_the_one_milestone_nobody_is_on_and_counts_several', () => {
		const one = [m('Modelling', { assignees: [{ user_id: 'u1' }] }), m('Lighting'), m('Final delivery', { kind: 'delivery' })];
		expect(leftToDo({ milestones: one, clientPeople: 1, planEverSent: true })).toEqual(['nobody on Lighting']);
		const two = [m('Modelling'), m('Lighting'), m('Done', { status: 'done' })];
		expect(leftToDo({ milestones: two, clientPeople: 1, planEverSent: true })).toEqual(['nobody on 2 milestones']);
	});

	it('a_milestone_whose_tasks_have_people_is_not_empty', () => {
		const tasks = [m('Modelling', { tasks: [{ assignee: { user_id: 'u1' } }] })];
		expect(leftToDo({ milestones: tasks, clientPeople: 1, planEverSent: true })).toEqual([]);
	});

	it('says_the_client_person_and_the_plan_only_when_known', () => {
		const ms = [m('Modelling', { assignees: [{ user_id: 'u1' }] })];
		expect(leftToDoLine({ milestones: ms, clientPeople: 0, planEverSent: false })).toBe('Left to do: no client person, plan not sent.');
		// Someone who may not see the client's people is not told about them.
		expect(leftToDoLine({ milestones: ms, clientPeople: null, planEverSent: false })).toBe('Left to do: plan not sent.');
		expect(leftToDoLine({ milestones: ms, clientPeople: 2, planEverSent: true })).toBe('');
		// No plan at all: nothing to send yet.
		expect(leftToDo({ milestones: [], clientPeople: 1, planEverSent: false })).toEqual([]);
	});
});
