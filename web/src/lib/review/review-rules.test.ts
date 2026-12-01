import { describe, expect, it } from 'vitest';
import {
	approveNotes,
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
});
