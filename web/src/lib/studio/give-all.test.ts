import { describe, expect, it } from 'vitest';
import { givable, giveAllBody, undoBody } from './give-all';

const m = (id: string, people: string[], over: object = {}) => ({ id, status: 'not_started', tasks: [], assignees: people.map((user_id) => ({ user_id, name: user_id })), ...over }) as never;
const plan = [m('done', ['a'], { status: 'done' }), m('one', ['a', 'b']), m('two', []), m('mine', ['c']), m('split', [], { tasks: [{ id: 't' }] })];

describe('give all to', () => {
	it('changes_the_open_milestones_without_tasks_and_names_every_row', () => {
		expect(givable(plan).map((x: { id: string }) => x.id)).toEqual(['one', 'two', 'mine']);
		expect(giveAllBody(plan, 'c')).toEqual({ rows: [{ id: 'done' }, { id: 'one', user_ids: ['c'] }, { id: 'two', user_ids: ['c'] }, { id: 'mine' }, { id: 'split' }], remove: [] });
	});
	it('undo_gives_each_its_own_people_back', () => {
		expect(undoBody(plan, 'c').rows).toEqual([{ id: 'done' }, { id: 'one', user_ids: ['a', 'b'] }, { id: 'two', user_ids: [] }, { id: 'mine' }, { id: 'split' }]);
	});
});
