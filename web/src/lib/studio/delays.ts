/**
 * The words of delays and pauses on the studio's project page (owner decision, 18 Dec 2026). The
 * server works out what moves (`GET /api/projects/{id}/delays`); these only say it. Counts are
 * working days; the client never reads any of this.
 */
import type { components } from '$lib/api/schema';
import { rowDay } from '$lib/format';
import { daysBetween } from './things';

type S = components['schemas'];
export type DelaysView = S['DelaysView'];
export type Suggestion = S['SuggestionView'];
export type MoveView = S['MoveView'];

/** "3 working days". */
export const workingDays = (n: number): string => `${n} working ${n === 1 ? 'day' : 'days'}`;

/** The banner's title. */
export function suggestionTitle(s: Suggestion, client: string, today: string): string {
	if (s.cause === 'studio_late') return `${s.milestone_name} is late`;
	const who = `${client}’s feedback on ${s.milestone_name}`;
	// The whole lateness in calendar days, as the milestone's row counts it. `s.days` is something
	// else: the working days the plan still has to move, less after a first move.
	const n = Math.max(1, daysBetween(s.due_on, s.arrived_on ?? today));
	const late = `${n} ${n === 1 ? 'day' : 'days'} late`;
	return s.arrived_on ? `${who} came ${late}` : `${who} is ${late}`;
}

/** The line under it: what happened and what the press does. */
export function suggestionLine(s: Suggestion, today: string): string {
	const due = rowDay(s.due_on, today);
	const after = s.moves.length > 1 ? ` and the ${s.moves.length - 1 === 1 ? 'step' : `${s.moves.length - 1} steps`} after it` : '';
	if (s.cause === 'studio_late') return `It was due ${due} and is not done yet. When will it be?`;
	if (s.arrived_on)
		return `Due ${due}, arrived ${rowDay(s.arrived_on, today)}. ${workingDays(s.days)} still to move in the plan: move ${s.milestone_name}${after}?`;
	return `It was due ${due}, ${workingDays(s.days)} still to move in the plan so far. Dates are suggested when it arrives; you can move them now.`;
}

/** "Delivery Fri 22 Jan → Thu 28 Jan", when the delivery moves. */
export function deliveryMove(moves: MoveView[], today: string): string {
	const d = moves.find((m) => m.kind === 'delivery');
	return d ? `Delivery ${rowDay(d.from, today)} → ${rowDay(d.to, today)}` : 'Delivery stays as it is';
}

/** Why "Move only steps before delivery" is not offered, or why nothing can move now. */
export function refusedText(code: string | null | undefined, client: string): string {
	switch (code) {
		case 'past_delivery':
			return 'A step would land after delivery, so delivery has to move too.';
		case 'plan_sent':
			return `The plan is with ${client}: move dates once they answer, or take the plan back.`;
		case 'date_change_pending':
			return `A date change for a step here waits for ${client}'s answer.`;
		case 'dates_out_of_order':
			return 'The steps would be out of order.';
		case 'too_many_days':
			return 'That is more than the portal moves in one go. Change the dates by hand.';
		case 'nothing_to_move':
			return 'Nothing open to move.';
		default:
			return code ? 'These dates cannot move from here now.' : '';
	}
}

/** "On hold since Mon 11 Jan". */
export const onHoldLine = (since: string, today: string): string => `On hold since ${rowDay(since, today)}`;

/** The resume dialog's question. */
export function resumeLine(since: string, days: number, today: string, moves = true): string {
	if (days === 0) return `On hold since ${rowDay(since, today)}: not a full working day, so no date moves.`;
	if (!moves) return `On hold from ${rowDay(since, today)} to today: ${workingDays(days)}. The dates stay as they are.`;
	return `On hold from ${rowDay(since, today)} to today: ${workingDays(days)}. Move every open step by ${workingDays(days)}?`;
}

/** The moves as the dialog shows them: what the client agreed is marked. */
export const moveRows = (moves: MoveView[], today: string): { id: string; name: string; from: string; to: string; agreed: boolean }[] =>
	moves.map((m) => ({ id: m.milestone_id, name: m.milestone_name, from: rowDay(m.from, today), to: rowDay(m.to, today), agreed: m.agreed }));

/** What the server checks the press against: each step and its new due day. */
export const shown = (moves: MoveView[]): { milestone_id: string; to: string }[] => moves.map((m) => ({ milestone_id: m.milestone_id, to: m.to }));

/** What the reader may press on a suggestion: move the dates or ask the client (`can_move`, the
 *  project's Lead since B19), and keep them as they are (`can_keep`, the team too: nothing reaches
 *  the client). Nothing on an archived project or a preview. */
export function bannerPowers(delays: Pick<DelaysView, 'can_move' | 'can_keep'> | null | undefined, readOnly = false): { move: boolean; keep: boolean; any: boolean } {
	const move = !readOnly && !!delays?.can_move;
	const keep = !readOnly && !!delays?.can_keep;
	return { move, keep, any: move || keep };
}

/** Under Keep dates, for a reader who may keep but not move: who does the rest. */
export const keepOnlyLine = (lead: string | null | undefined, client: string): string =>
	`${lead?.trim() || 'The project’s Lead'} moves the dates or asks ${client}.`;
