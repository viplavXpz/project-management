import { describe, expect, it } from 'vitest';
import {
	approvedText,
	approveNotes,
	carriedText,
	recordAnswerOpen,
	recordApprovalItems,
	hasSnapshot,
	leavesMarkMode,
	markModeAfterSave,
	noteDetail,
	scrollToRevealPoint,
	shouldRefresh
} from './review-rules';

describe('review_page_rules', () => {
	it('asks for a snapshot only when the comment has one (QA-7)', () => {
		expect(hasSnapshot({ has_snapshot: true })).toBe(true);
		expect(hasSnapshot({ has_snapshot: false })).toBe(false);
		// A client comment has no such key at all.
		expect(hasSnapshot({})).toBe(false);
	});

	it('mark mode: off after a save on touch, kept with a mouse (P-15)', () => {
		expect(markModeAfterSave('point', true)).toBe('off');
		expect(markModeAfterSave('rect', true)).toBe('off');
		expect(markModeAfterSave('point', false)).toBe('point');
		expect(markModeAfterSave('off', false)).toBe('off');
	});

	it('Escape leaves mark mode only when nothing else is open (P-15)', () => {
		expect(leavesMarkMode('Escape', 'point', false)).toBe(true);
		expect(leavesMarkMode('Escape', 'off', false)).toBe(false);
		expect(leavesMarkMode('Escape', 'point', true)).toBe(false);
		expect(leavesMarkMode('Enter', 'point', false)).toBe(false);
	});

	it('scrolls a point above the bottom sheet (QA-6)', () => {
		// The sheet starts at y=500; a point at 620 must move to 476 (24 above).
		expect(scrollToRevealPoint(620, 500)).toBe(144);
		expect(scrollToRevealPoint(300, 500)).toBe(0);
		expect(scrollToRevealPoint(null, 500)).toBe(0);
	});

	it('the Approve dialog names unchecked changes and the delivery sign-off (P-11)', () => {
		expect(approveNotes(3, 1)).toEqual([
			'Approving also confirms the 2 changes you have not checked yet.',
			'If this is the final review, approving it is your sign-off for delivery.'
		]);
		expect(approveNotes(1, 0)[0]).toBe('Approving also confirms the 1 change you have not checked yet.');
		expect(approveNotes(2, 2)).toEqual(['If this is the final review, approving it is your sign-off for delivery.']);
		expect(approveNotes(0, 0)).toHaveLength(1);
	});

	it('quotes the recorded note, or says nothing (P-9)', () => {
		expect(noteDetail('Approved on the call.')).toBe('“Approved on the call.”');
		expect(noteDetail('  ')).toBe('');
		expect(noteDetail(undefined)).toBe('');
	});

	it('does not refresh twice in a row when focus and visibility both fire (P-14)', () => {
		expect(shouldRefresh(1000, 1500)).toBe(false);
		expect(shouldRefresh(1000, 4000)).toBe(true);
		expect(shouldRefresh(0, 10)).toBe(false);
	});

	it('the Approve dialog warns that sent comments not made yet stay unmade (CLIENT-9)', () => {
		expect(approveNotes(0, 0, 2)).toEqual([
			'2 comments you sent are not made yet. Approving accepts the version as it is: the studio will not make them.',
			'If this is the final review, approving it is your sign-off for delivery.'
		]);
		expect(approveNotes(0, 0, 1)[0]).toBe(
			'1 comment you sent is not made yet. Approving accepts the version as it is: the studio will not make it.'
		);
		expect(approveNotes(0, 0, 0)).toHaveLength(1);
	});

	it('says who approved: you, a colleague or the studio (CLIENT-2)', () => {
		expect(approvedText({ on: '2026-12-04', by_you: true })).toBe('You approved this on 4 Dec.');
		expect(approvedText({ on: '2026-12-04', by_you: false, by_name: 'Riya' })).toBe('Riya approved this on 4 Dec.');
		expect(approvedText({ on: '2026-12-04', by_you: false })).toBe('Approved on 4 Dec.');
	});

	it('names the changes not made yet and where they were asked (CLIENT-3)', () => {
		expect(carriedText([{ comment_id: 'a', number: 4, version_id: 'v1', version_client_number: 1 }])).toBe(
			'Not made yet: comment 4 (Version 1).'
		);
		expect(
			carriedText([
				{ comment_id: 'a', number: 4, version_id: 'v1', version_client_number: 1 },
				{ comment_id: 'b', number: 7, version_id: 'v2', version_client_number: 2 }
			])
		).toBe('Not made yet: comment 4 (Version 1), comment 7 (Version 2).');
		expect(carriedText([])).toBe('');
	});

	it('offers "Record their answer" only when there is something to record (STUDIO-9)', () => {
		expect(recordAnswerOpen({ logged: 0, checkable: 0, approvable: 0 })).toBe(false);
		expect(recordAnswerOpen({ logged: 1, checkable: 0, approvable: 0 })).toBe(true);
		expect(recordAnswerOpen({ logged: 0, checkable: 2, approvable: 0 })).toBe(true);
		expect(recordAnswerOpen({ logged: 0, checkable: 0, approvable: 1 })).toBe(true);
	});

	it('warns before recording an approval over logged feedback (STUDIO-9)', () => {
		expect(recordApprovalItems(false, 0)).toEqual([]);
		expect(recordApprovalItems(false, 2)).toEqual([
			'2 comments you logged for the client are not recorded yet: recording the approval leaves them unsent.'
		]);
		expect(recordApprovalItems(true, 1)).toEqual([
			'The client has started this review in the portal; anything they have not sent will not be sent.',
			'1 comment you logged for the client is not recorded yet: recording the approval leaves it unsent.'
		]);
	});
});
