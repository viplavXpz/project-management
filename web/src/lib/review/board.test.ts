import { describe, expect, it } from 'vitest';
import {
	ASSIGNABLE_STATUSES,
	allowedActions,
	filterBoard,
	isWaiting,
	reopenLabel,
	selectableIds,
	toggleAll,
	toggleOne,
	type BoardComment,
	type BoardFilters
} from './board';

const none: BoardFilters = { round: '', status: '', assignee: '', item: '', mine: false };

function row(id: string, over: Partial<BoardComment> = {}): BoardComment {
	return {
		id,
		status: 'open',
		round_id: 'r1',
		item_id: 'i1',
		side: 'client',
		assignee: undefined,
		...over
	};
}

const rounds = [
	{ id: 'r1', extra_status: undefined },
	{ id: 'r2', extra_status: 'pending' as const },
	{ id: 'r3', extra_status: 'approved' as const }
];

describe('board_filters_and_bulk_selection', () => {
	const rows = [
		row('a', { assignee: { user_id: 'u1', name: 'Arun' } }),
		row('b', { status: 'in_progress', assignee: { user_id: 'u2', name: 'Bea' }, item_id: 'i2' }),
		row('c', { round_id: 'r2' }),
		row('d', { status: 'not_changing' }),
		row('e', { round_id: 'r3', side: 'studio', status: 'resolved' })
	];

	it('filters by round, status, assignee and item, and "assigned to me"', () => {
		const ids = (f: Partial<BoardFilters>) => filterBoard(rows, { ...none, ...f }, 'u1').map((r) => r.id);
		expect(ids({})).toEqual(['a', 'b', 'c', 'd', 'e']);
		expect(ids({ round: 'r2' })).toEqual(['c']);
		expect(ids({ status: 'in_progress' })).toEqual(['b']);
		expect(ids({ assignee: 'u2' })).toEqual(['b']);
		expect(ids({ assignee: 'none' })).toEqual(['c', 'd', 'e']);
		expect(ids({ item: 'i2' })).toEqual(['b']);
		expect(ids({ mine: true })).toEqual(['a']);
		// Filters combine.
		expect(ids({ round: 'r1', status: 'open' })).toEqual(['a']);
	});

	it('a row of a pending extra round waits and cannot be worked', () => {
		expect(isWaiting(rows[2], rounds)).toBe(true);
		expect(isWaiting(rows[0], rounds)).toBe(false);
		expect(isWaiting(rows[4], rounds)).toBe(false);
		expect(allowedActions(rows[2], true, rounds)).toEqual({
			assign: false,
			start: false,
			notChanging: false,
			reopen: false,
			resolve: false,
			waiting: true
		});
	});

	it('offers the actions the rules allow for each status and side', () => {
		const a = (r: BoardComment) => allowedActions(r, true, rounds);
		expect(a(rows[0])).toMatchObject({ assign: true, start: true, notChanging: true, reopen: false });
		expect(a(rows[1])).toMatchObject({ start: false, notChanging: true, reopen: true });
		expect(a(rows[3])).toMatchObject({ assign: false, reopen: true, start: false });
		expect(a(rows[4])).toMatchObject({ assign: false, resolve: false, reopen: true });
		expect(a(row('f', { side: 'studio' }))).toMatchObject({ resolve: true, start: false, notChanging: false });
		// Without the assign capability there is no Assign.
		expect(allowedActions(rows[0], false, rounds).assign).toBe(false);
	});

	it('selects and clears rows in bulk, and only rows that can be assigned', () => {
		expect(ASSIGNABLE_STATUSES).toContain('open');
		const ids = selectableIds(filterBoard(rows, none, 'u1'), rounds);
		// c waits for an extra round, d and e are closed.
		expect(ids).toEqual(['a', 'b']);
		let sel = new Set<string>();
		sel = toggleOne(sel, 'a');
		expect([...sel]).toEqual(['a']);
		sel = toggleOne(sel, 'a');
		expect(sel.size).toBe(0);
		sel = toggleAll(sel, ids);
		expect([...sel].sort()).toEqual(['a', 'b']);
		sel = toggleAll(sel, ids);
		expect(sel.size).toBe(0);
	});
});

describe('reopen_label_by_status', () => {
	it('only resolved and not-changing comments are "Reopened"; an in-progress one is a start taken back (QA-10)', () => {
		expect(reopenLabel('resolved')).toBe('Reopen');
		expect(reopenLabel('not_changing')).toBe('Reopen');
		// The transition table (`Reopen = undo not_changing/in_progress`) still allows the move.
		expect(reopenLabel('in_progress')).toBe('Undo start');
		expect(allowedActions(row('p', { status: 'in_progress' }), true, []).reopen).toBe(true);
	});
});
