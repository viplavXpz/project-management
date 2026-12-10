/**
 * The studio feedback board's rules (Plan 4 Slice E): which comments the filters show, which
 * actions a row offers, which rows a bulk assign may take. Pure, so it is unit-tested; the API
 * refuses whatever the page would wrongly offer (`bad_transition`, `extra_round_pending`), and
 * these functions keep the page from offering it (an action shown that the API refuses is the
 * bug class the reviews found most).
 */
import type { CommentStatus } from './types';

/** What the board needs of a studio comment. */
export interface BoardComment {
	id: string;
	status: CommentStatus;
	side: 'client' | 'studio';
	round_id?: string | null;
	item_id: string;
	assignee?: { user_id?: string | null; name: string } | null;
}

/** What the board needs of a round. */
export interface BoardRound {
	id: string;
	extra_status?: 'pending' | 'approved' | 'declined' | 'withdrawn' | null;
}

export interface BoardFilters {
	round: string;
	status: string;
	/** A user id, `none` (unassigned) or '' (anyone). */
	assignee: string;
	item: string;
	/** "Assigned to me". */
	mine: boolean;
}

/** Statuses a comment can still be given to someone in (not verified, not changing, resolved). */
export const ASSIGNABLE_STATUSES: readonly CommentStatus[] = ['open', 'in_progress', 'reopened', 'addressed'];

export function filterBoard<T extends BoardComment>(rows: T[], f: BoardFilters, me: string | null): T[] {
	return rows.filter((r) => {
		if (f.round && r.round_id !== f.round) return false;
		if (f.status && r.status !== f.status) return false;
		if (f.item && r.item_id !== f.item) return false;
		const who = r.assignee?.user_id ?? null;
		if (f.assignee === 'none' && r.assignee) return false;
		if (f.assignee && f.assignee !== 'none' && who !== f.assignee) return false;
		if (f.mine && (!me || who !== me)) return false;
		return true;
	});
}

/** The comment belongs to an extra round that a Lead Artist has not accepted yet (D6: work waits). */
export function isWaiting(c: BoardComment, rounds: BoardRound[]): boolean {
	if (!c.round_id) return false;
	return rounds.find((r) => r.id === c.round_id)?.extra_status === 'pending';
}

export interface RowActions {
	assign: boolean;
	start: boolean;
	notChanging: boolean;
	reopen: boolean;
	resolve: boolean;
	/** Shown as "Waiting for a Lead Artist to accept the extra round". */
	waiting: boolean;
}

/** The actions a row offers, following `domain::review::studio_transition`. */
export function allowedActions(c: BoardComment, mayAssign: boolean, rounds: BoardRound[]): RowActions {
	if (isWaiting(c, rounds)) {
		return { assign: false, start: false, notChanging: false, reopen: false, resolve: false, waiting: true };
	}
	const s = c.status;
	const client = c.side === 'client';
	return {
		assign: mayAssign && ASSIGNABLE_STATUSES.includes(s),
		start: client && (s === 'open' || s === 'reopened'),
		notChanging: client && (s === 'open' || s === 'in_progress' || s === 'reopened'),
		reopen: client ? s === 'in_progress' || s === 'not_changing' : s === 'resolved',
		resolve: !client && s === 'open',
		waiting: false
	};
}

/**
 * The words of the reopen button. The transition table lets a studio undo `in_progress` as well
 * as `not_changing` (`Reopen = undo → open`), but a comment someone is working on is not
 * "reopened": it reads "Undo start" (QA-10).
 */
export function reopenLabel(status: CommentStatus): string {
	return status === 'in_progress' ? 'Undo start' : 'Reopen';
}

/** The rows a bulk assign may take: those that can be given to someone now. */
export function selectableIds(rows: BoardComment[], rounds: BoardRound[]): string[] {
	return rows.filter((r) => allowedActions(r, true, rounds).assign).map((r) => r.id);
}

export function toggleOne(sel: Set<string>, id: string): Set<string> {
	const next = new Set(sel);
	if (!next.delete(id)) next.add(id);
	return next;
}

/** Select every id, or clear when they are all selected already. */
export function toggleAll(sel: Set<string>, ids: string[]): Set<string> {
	return ids.length > 0 && ids.every((id) => sel.has(id)) ? new Set() : new Set(ids);
}
