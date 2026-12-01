/**
 * The drag state machine (Plan 5 S2): a pure reducer, so every rule of dragging is tested
 * without a browser.
 *
 * `idle → pressed → dragging{mode, deltaDays, target} → dropped | cancelled`.
 *
 * - A press becomes a drag after DRAG_THRESHOLD pixels; before that, releasing is a click.
 * - Dates snap to whole days (`round(dx / dayWidth)`).
 * - The grab decides the mode: the body shifts both ends, the start or end handle resizes one.
 *   A press that moves mostly up or down is a `row` change (reassign) with no date change.
 * - The row under the pointer is the target: a person (by person only), or the tray.
 * - Escape cancels.
 *
 * `changeFromDrop` turns a drop into the parts of a change request. The server still decides:
 * this only says what the person meant.
 */
import { addDays, daysBetween } from './dates';
import type { ViewMode } from './types';

export const DRAG_THRESHOLD = 4;

export type GrabMode = 'shift' | 'start' | 'end';
/**
 * What is under the pointer: a row, the tray, or `outside` (the header band, the name column,
 * the space below the rows, off the page): dropping there cancels.
 */
export type Target = { kind: 'row'; id: string } | { kind: 'tray' } | { kind: 'outside' } | null;

/** The part of an element `targetFromElements` needs (so it is tested without a browser). */
interface Hit {
	closest?: (selector: string) => { dataset?: DOMStringMap | Record<string, string> } | null;
}

/**
 * The target for the elements under a point, top first (`document.elementsFromPoint`). The bar
 * being dragged is looked through. The first thing that is not it decides: the sticky header band
 * and a row's name column are `outside` even though a row lies under or around them.
 */
export function targetFromElements(els: readonly Hit[]): Target {
	for (const el of els) {
		if (el.closest?.('[data-dragging]')) continue;
		if (el.closest?.('[data-timeline-header]') || el.closest?.('[data-row-head]')) return { kind: 'outside' };
		const row = el.closest?.('[data-row-id]');
		if (row?.dataset?.rowId) return { kind: 'row', id: row.dataset.rowId };
		if (el.closest?.('[data-tray-drop]')) return { kind: 'tray' };
	}
	return { kind: 'outside' };
}

export type DragState =
	| { phase: 'idle' }
	| {
			phase: 'pressed';
			x: number;
			y: number;
			mode: GrabMode;
			start: string;
			end: string;
			origin: string | null;
	  }
	| {
			phase: 'dragging';
			x: number;
			y: number;
			mode: GrabMode | 'row';
			handle: GrabMode;
			start: string;
			end: string;
			origin: string | null;
			deltaDays: number;
			target: Target;
	  }
	| {
			phase: 'dropped';
			mode: GrabMode | 'row';
			start: string;
			end: string;
			origin: string | null;
			deltaDays: number;
			target: Target;
	  }
	| { phase: 'cancelled' };

export type DragEvent =
	| { type: 'press'; x: number; y: number; mode: GrabMode; start: string; end: string; origin: string | null }
	| { type: 'move'; x: number; y: number; dayWidth: number; target: Target }
	| { type: 'release' }
	| { type: 'escape' };

export function reduce(state: DragState, ev: DragEvent): DragState {
	switch (ev.type) {
		case 'press':
			return { phase: 'pressed', x: ev.x, y: ev.y, mode: ev.mode, start: ev.start, end: ev.end, origin: ev.origin };
		case 'escape':
			return state.phase === 'pressed' || state.phase === 'dragging' ? { phase: 'cancelled' } : state;
		case 'release':
			if (state.phase === 'pressed') return { phase: 'idle' };
			if (state.phase === 'dragging') {
				const { mode, start, end, origin, deltaDays, target } = state;
				return { phase: 'dropped', mode, start, end, origin, deltaDays, target };
			}
			return state;
		case 'move': {
			if (state.phase === 'pressed') {
				const dx = ev.x - state.x;
				const dy = ev.y - state.y;
				if (Math.hypot(dx, dy) < DRAG_THRESHOLD) return state;
				const vertical = state.mode === 'shift' && Math.abs(dx) < DRAG_THRESHOLD && Math.abs(dy) >= DRAG_THRESHOLD;
				return {
					phase: 'dragging',
					x: state.x,
					y: state.y,
					mode: vertical ? 'row' : state.mode,
					handle: state.mode,
					start: state.start,
					end: state.end,
					origin: state.origin,
					deltaDays: vertical ? 0 : Math.round(dx / ev.dayWidth),
					target: ev.target
				};
			}
			if (state.phase === 'dragging') {
				return {
					...state,
					deltaDays: state.mode === 'row' ? 0 : Math.round((ev.x - state.x) / ev.dayWidth),
					target: ev.target
				};
			}
			return state;
		}
	}
}

/** The dates a drag asks for: one end never passes the other. */
export function draggedDates(
	mode: GrabMode | 'row',
	start: string,
	end: string,
	deltaDays: number
): { start: string; end: string } {
	switch (mode) {
		case 'shift':
			return { start: addDays(start, deltaDays), end: addDays(end, deltaDays) };
		case 'start': {
			const s = addDays(start, deltaDays);
			return { start: daysBetween(s, end) < 0 ? end : s, end };
		}
		case 'end': {
			const e = addDays(end, deltaDays);
			return { start, end: daysBetween(start, e) < 0 ? start : e };
		}
		default:
			return { start, end };
	}
}

export interface BarFacts {
	start: string;
	end: string;
	/** Whole-milestone assignees, or the task's one assignee. */
	people: string[];
	kind: 'milestone' | 'task' | 'band';
	/** Whether it may go to someone else; left out, it may. */
	canAssign?: boolean;
	/**
	 * A task only: whether it may grow its milestone (`milestone.edit`). When false, `within` (the
	 * milestone's span) bounds the dates a drag asks for (gate C-2).
	 */
	canStretch?: boolean;
	within?: { start: string; end: string };
}

export interface ChangeParts {
	dates?: { start: string; end: string };
	/** The drag went outside the milestone and was kept inside it: say why (`needs_milestone_edit`). */
	kept?: true;
	assignee?: { from: string | null; to: string | null };
}

/** `dates` kept inside `within`: moved whole when it fits, else each end clamped. */
export function keepInside(
	dates: { start: string; end: string },
	within: { start: string; end: string }
): { start: string; end: string } {
	let { start, end } = dates;
	const length = daysBetween(start, end);
	if (start < within.start) {
		start = within.start;
		end = addDays(start, length);
	} else if (end > within.end) {
		end = within.end;
		start = addDays(end, -length);
	}
	if (start < within.start) start = within.start;
	if (end > within.end) end = within.end;
	return { start, end };
}

/** The person a row id (`person:<id>`) stands for. */
export function personOf(rowId: string | null): string | null {
	return rowId?.startsWith('person:') ? rowId.slice('person:'.length) : null;
}

/**
 * What a finished drag asks for, or `null` when it asks for nothing (not dropped, back where it
 * started, a row change by project, a tray dropped on the tray, a drop outside the grid).
 */
export function changeFromDrop(state: DragState, bar: BarFacts, view: ViewMode): ChangeParts | null {
	if (state.phase !== 'dropped') return null;
	// Let go outside the grid (header band, name column, below the rows): nothing is written.
	if (state.target?.kind === 'outside') return null;
	const out: ChangeParts = {};
	let dates = draggedDates(state.mode, state.start, state.end, state.deltaDays);
	if (bar.kind === 'task' && bar.canStretch === false && bar.within) {
		const inside = keepInside(dates, bar.within);
		// Resizing one end keeps the other where it was; a shift keeps the length.
		const fixed =
			state.mode === 'start' ? { start: inside.start, end: dates.end } : state.mode === 'end' ? { start: dates.start, end: inside.end } : inside;
		if (fixed.start !== dates.start || fixed.end !== dates.end) {
			out.kept = true;
			dates = fixed;
		}
	}
	if (dates.start !== state.start || dates.end !== state.end) out.dates = dates;
	if (view === 'person' && bar.canAssign !== false && state.target) {
		const here = personOf(state.origin);
		// A milestone with several assignees: the one whose row it was dragged from.
		const from = here ?? bar.people[0] ?? null;
		const to = state.target.kind === 'tray' ? null : personOf(state.target.id);
		const moved = state.target.kind === 'tray' ? state.origin !== null : to !== here;
		if (moved && to !== from) out.assignee = { from, to };
	}
	return out.dates || out.assignee || out.kept ? out : null;
}
