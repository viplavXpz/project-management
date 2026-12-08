import { describe, expect, it } from 'vitest';
import { initials, isOpen, showsWork, reviewFacts, stateOf, versionTitle, type Row } from './milestones';

const today = '2026-12-02';
const row = (over: object): Row => ({ id: 'm', name: 'Hero', kind: 'review', status: 'in_progress', position: 0, dates_placeholder: false, planned_start: today, planned_end: today, ...over }) as unknown as Row;

describe('a milestone row', () => {
	it('says_its_state_in_one_word_with_the_reason_for_trouble', () => {
		expect(stateOf(row({ status: 'done', overdue_days: 3 }))).toEqual({ kind: 'done' });
		expect(stateOf(row({ review: { state: 'with_client' } }))).toEqual({ kind: 'with_client' });
		expect(stateOf(row({ review: { state: 'with_client', client_overdue_days: 1 } }))).toEqual({ kind: 'late', text: 'Client 1 day late' });
		expect(stateOf(row({ review: { state: 'extra_pending' } })).text).toBe('Extra round to answer');
		expect(stateOf(row({ kind: 'internal', overdue_days: 3 }))).toEqual({ kind: 'late', text: '3 days over' });
		expect(stateOf(row({ status: 'not_started' }))).toEqual({ kind: 'not_started' });
	});
	it('finished_rows_stay_closed', () => {
		expect(isOpen(row({ status: 'done', latest_version: {} }))).toBe(false);
		expect(isOpen(row({}))).toBe(true);
		expect(isOpen(row({ status: 'not_started' }))).toBe(false);
		expect(isOpen(row({ status: 'not_started', latest_version: { id: 'v' } }))).toBe(true);
	});
	it('a_draft_is_never_called_a_version', () => {
		expect(versionTitle(row({ latest_version: { number: 2, with_client: false, files: 3, files_ready: 1 } }), today)).toBe('Draft 2, not shared, 1 of 3 files ready');
		expect(versionTitle(row({ latest_version: { number: 4, client_number: 2, with_client: true, given_on: '2026-12-01', files: 1, files_ready: 1 } }), today)).toBe('Version 2, shared yesterday');
		expect(versionTitle(row({ latest_version: { number: 1, is_final: true, with_client: false, files: 1, files_ready: 1 } }), today)).toBe('Final files, not delivered');
	});
	it('facts', () => {
		expect(
			reviewFacts(row({ latest_version: { id: 'b' }, review: { state: 'with_client', version_id: 'a', client_number: 1, feedback_due_on: '2026-12-04' }, comments: { open: 2, unassigned: 1, done: 1 } }), today)
		).toEqual(['the client has Version 1', 'feedback due Fri 4 Dec', '2 open comments', '1 not assigned', '1 done, waiting for the next version']);
		expect([initials('Riya Kapoor'), initials('Lena'), initials('Ana de la Cruz')]).toEqual(['RK', 'L', 'AC']);
	});
});

describe('showsWork: the second line of a milestone with its files and Add files', () => {
	it('shows on every review milestone for someone who may add files, started or not', () => {
		expect(showsWork(row({ status: 'not_started' }), 'review', true)).toBe(true);
		expect(showsWork(row({ status: 'not_started' }), 'internal', true)).toBe(true);
	});
	it('stays as before for someone who may not add files', () => {
		expect(showsWork(row({ status: 'not_started' }), 'review', false)).toBe(false);
		expect(showsWork(row({}), 'review', false)).toBe(true);
	});
	it('a done milestone stays one line, and the delivery keeps its own place', () => {
		expect(showsWork(row({ status: 'done', latest_version: {} }), 'review', true)).toBe(false);
		expect(showsWork(row({ status: 'not_started' }), 'delivery', true)).toBe(false);
	});
});
