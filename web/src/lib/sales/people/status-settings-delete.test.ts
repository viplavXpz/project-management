import { describe, expect, it } from 'vitest';
import { STATUS_MESSAGES, createBody, deletePlan, patchBody, statusDetail, type StatusRow } from './status-settings-delete';

const s = (code: string, o: Partial<StatusRow> = {}): StatusRow => ({
	code, short_code: code, label: code.toLowerCase(), lane: 'working', colour: 'grey', needs_follow_up: false, quick_button: false,
	hidden: false, position: 0, people: 0, system: false, deletable: true, ...o
});

describe('deletePlan reads what the server says', () => {
	const list = [s('UNKNOWN', { system: true, deletable: false, label: 'Not yet called' }), s('HP', { people: 3 }), s('WARM'), s('DC', { deletable: false })];
	it('refuses_what_the_server_says_cannot_be_deleted', () => {
		expect(deletePlan(list, 'UNKNOWN')).toEqual({ kind: 'refused' });
		expect(deletePlan(list, 'DC')).toEqual({ kind: 'refused' });
	});
	it('deletes_at_once_when_nobody_is_on_it', () => {
		expect(deletePlan(list, 'WARM')).toEqual({ kind: 'delete' });
	});
	it('asks_where_to_move_the_people_by_name', () => {
		const plan = deletePlan(list, 'Hp'.toUpperCase());
		expect(plan.kind).toBe('move');
		if (plan.kind !== 'move') return;
		expect(plan.title).toBe('Move its 3 people to…');
		expect(plan.targets).toEqual([
			{ value: 'UNKNOWN', label: 'Not yet called' },
			{ value: 'WARM', label: 'warm' },
			{ value: 'DC', label: 'dc' }
		]);
	});
	it('says_person_for_one_and_leaves_out_hidden_targets', () => {
		const plan = deletePlan([s('A', { people: 1 }), s('B', { hidden: true }), s('C')], 'A');
		if (plan.kind !== 'move') throw new Error('move');
		expect(plan.title).toBe('Move its 1 person to…');
		expect(plan.targets.map((t) => t.value)).toEqual(['C']);
	});
});

describe('bodies', () => {
	it('create_sends_the_shown_code_and_the_switches', () => {
		expect(createBody({ label: ' Warm  lead ', short_code: 'WL', lane: 'working', needs_follow_up: true, quick_button: false, hidden: false })).toEqual({
			label: 'Warm lead', short_code: 'WL', lane: 'working', needs_follow_up: true, quick_button: false, hidden: false
		});
	});
	it('patch_sends_only_what_changed', () => {
		const before = s('HP', { label: 'Hot' });
		expect(patchBody(before, { ...before })).toEqual({});
		expect(patchBody(before, { ...before, label: 'Hot prospect', short_code: 'HOT', hidden: true })).toEqual({ label: 'Hot prospect', short_code: 'HOT', hidden: true });
	});
	it('patch_never_sends_the_lane_of_a_system_status', () => {
		const before = s('NR', { system: true, deletable: false });
		expect(patchBody(before, { ...before, lane: 'closed' })).toEqual({});
	});
});

describe('words', () => {
	it('shows_the_code_first_then_what_is_on', () => {
		expect(statusDetail(s('HP', { needs_follow_up: true, quick_button: true, hidden: true }))).toBe('HP · Needs a date · Quick button · Hidden');
		expect(statusDetail(s('HP', { short_code: 'HOT' }))).toBe('HOT');
	});
	it('has_the_servers_sentences_for_refusals', () => {
		expect(STATUS_MESSAGES.code_taken).toBe('Another status already has that code.');
		expect(STATUS_MESSAGES.system_status).toBe('The tool sets this status itself. Hide it instead.');
	});
});
