import { describe, expect, it } from 'vitest';
import {
	recordAnswerOpen,
	hasSnapshot,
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

	it('scrolls a point above the bottom sheet (QA-6)', () => {
		// The sheet starts at y=500; a point at 620 must move to 476 (24 above).
		expect(scrollToRevealPoint(620, 500)).toBe(144);
		expect(scrollToRevealPoint(300, 500)).toBe(0);
		expect(scrollToRevealPoint(null, 500)).toBe(0);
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

	it('offers "Record their answer" only when there is something to record (STUDIO-9)', () => {
		expect(recordAnswerOpen({ logged: 0, checkable: 0, approvable: 0 })).toBe(false);
		expect(recordAnswerOpen({ logged: 1, checkable: 0, approvable: 0 })).toBe(true);
		expect(recordAnswerOpen({ logged: 0, checkable: 2, approvable: 0 })).toBe(true);
		expect(recordAnswerOpen({ logged: 0, checkable: 0, approvable: 1 })).toBe(true);
	});
});
