import { describe, expect, it } from 'vitest';
import { SYSTEM_CODES, addStatus, deletePlan, isSystem, statusDetail } from './status-settings-delete';
import type { EditableStatus } from './status-settings';

const s = (code: string, o: Partial<EditableStatus> = {}): EditableStatus => ({
	code, label: code.toLowerCase(), lane: 'working', needs_follow_up: false, quick_button: false, hidden: false, builtin: false, ...o
});

describe('deletePlan', () => {
	const list = [s('UNKNOWN'), s('NR'), s('HP'), s('WARM')];
	it('refuses_the_six_the_tool_sets_by_itself', () => {
		expect(SYSTEM_CODES).toEqual(['UNKNOWN', 'NR', 'RE', 'NNF', 'MS', 'CO']);
		for (const c of SYSTEM_CODES) expect(isSystem(c)).toBe(true);
		expect(deletePlan(list, 'NR', 0)).toEqual({ kind: 'refused' });
	});
	it('deletes_at_once_when_nobody_is_on_it', () => {
		expect(deletePlan(list, 'HP', 0)).toEqual({ kind: 'delete' });
	});
	it('asks_where_to_move_the_people_when_some_are_on_it', () => {
		const plan = deletePlan(list, 'HP', 3);
		expect(plan.kind).toBe('move');
		if (plan.kind === 'move') {
			expect(plan.people).toBe(3);
			expect(plan.targets.map((t) => t.value)).toEqual(['UNKNOWN', 'NR', 'WARM']);
			expect(plan.title).toBe('Move its 3 people to…');
		}
	});
	it('says_person_for_one_and_offers_names_not_codes', () => {
		const plan = deletePlan([s('A', { label: 'Alpha' }), s('B', { label: 'Beta' })], 'A', 1);
		if (plan.kind !== 'move') throw new Error('move');
		expect(plan.title).toBe('Move its 1 person to…');
		expect(plan.targets).toEqual([{ value: 'B', label: 'Beta' }]);
	});
	it('shows_the_name_of_unknown_not_the_word', () => {
		const plan = deletePlan([s('UNKNOWN', { label: 'Not yet called' }), s('HP')], 'HP', 2);
		if (plan.kind !== 'move') throw new Error('move');
		expect(plan.targets[0].label).toBe('Not yet called');
	});
});

describe('addStatus', () => {
	it('adds_with_the_chosen_code', () => {
		const r = addStatus([s('HP')], { name: ' Warm  lead ', code: 'WL', lane: 'working' });
		expect(r.ok && r.list.at(-1)).toMatchObject({ code: 'WL', label: 'Warm lead', builtin: false });
	});
	it('refuses_a_taken_or_malformed_code_and_an_empty_name', () => {
		expect(addStatus([s('HP')], { name: 'x', code: 'HP', lane: 'working' })).toEqual({ ok: false, error: 'Another status already has that code.' });
		expect(addStatus([], { name: 'x', code: 'a b', lane: 'working' })).toMatchObject({ ok: false });
		expect(addStatus([], { name: ' ', code: 'A', lane: 'working' })).toEqual({ ok: false, error: 'Give the new status a name of up to 40 characters.' });
	});
});

describe('statusDetail', () => {
	it('puts_the_code_first_then_what_is_on', () => {
		expect(statusDetail(s('HP', { needs_follow_up: true, quick_button: true, hidden: true }))).toBe('HP · Needs a date · Quick button · Hidden');
		expect(statusDetail(s('HP'))).toBe('HP');
	});
});
