import { describe, expect, it } from 'vitest';
import { initials, isOpen, reviewFacts, stateOf, versionTitle, workLine, finishedLine, type Row } from './milestones';

const today = '2026-12-02';
const row = (over: object): Row => ({ id: 'm', name: 'Hero', kind: 'review', status: 'in_progress', position: 0, dates_placeholder: false, planned_start: today, planned_end: today, ...over }) as unknown as Row;

describe('a milestone row', () => {
	it('says_its_state_in_one_word_with_the_reason_for_trouble', () => {
		expect(stateOf(row({ status: 'done', overdue_days: 3 }))).toEqual({ kind: 'done' });
		expect(stateOf(row({ review: { state: 'with_client' } }))).toEqual({ kind: 'with_client' });
		expect(stateOf(row({ review: { state: 'with_client', client_overdue_days: 1 } }))).toEqual({ kind: 'late', text: 'Client 1 day late' });
		expect(stateOf(row({ review: { state: 'extra_pending' } })).text).toBe('Extra round to answer');
		expect(stateOf(row({ kind: 'internal', overdue_days: 3 }))).toEqual({ kind: 'late', text: '3 days late' });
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

describe('the line under a row', () => {
	it('a_milestone_that_has_not_started_has_none_and_one_under_way_offers_a_version', () => {
		expect(workLine(row({ status: 'not_started' }), true)).toBe(null);
		expect(workLine(row({}), true)).toBe('none_yet');
		expect(workLine(row({}), false)).toBe(null);
		expect(workLine(row({ status: 'not_started', latest_version: { id: 'v' } }), false)).toBe('version');
	});
	it('a_done_milestone_stays_one_line_and_the_delivery_keeps_its_own_place', () => {
		expect(workLine(row({ status: 'done', latest_version: {} }), true)).toBe(null);
		expect(workLine(row({ kind: 'delivery', status: 'not_started' }), true)).toBe(null);
		expect(workLine(row({ kind: 'delivery' }), true)).toBe('finals');
	});
	it('a_finished_one_says_when', () => {
		expect(finishedLine(row({}), today)).toBe('');
		expect(finishedLine(row({ status: 'done', completed_at: '2026-12-01T06:00:00Z' }), today)).toBe('Done Tue 1 Dec');
		expect(finishedLine(row({ status: 'done', review: { approved_on: '2026-11-30' } }), today)).toBe('Approved Mon 30 Nov');
		expect(finishedLine(row({ status: 'done', latest_version: { is_final: true, given_on: '2026-12-01' } }), today)).toBe('Delivered Tue 1 Dec');
	});
});

describe('on hold', () => {
	it('nothing_is_late', () => {
		expect(stateOf(row({ kind: 'internal', overdue_days: 3 }), true)).toEqual({ kind: 'in_progress' });
		expect(stateOf(row({ review: { state: 'with_client', client_overdue_days: 2 } }), true)).toEqual({ kind: 'with_client' });
		const held = reviewFacts(row({ latest_version: { id: 'a' }, review: { state: 'with_client', version_id: 'a', feedback_due_on: '2026-11-20' } }), today, true);
		expect(held).toEqual(['no due day while on hold']);
	});
});
