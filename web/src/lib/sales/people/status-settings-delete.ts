/** Creating, changing and deleting a status (Part 2). Pure; `StatusSettings.svelte` draws it. The
 *  server decides what is a system status and what can be deleted: the web reads the flags. */
import type { components } from '$lib/api/schema';
import type { Lane } from './types';

export type StatusRow = components['schemas']['StatusView'];

export const MAX_QUICK = 6;

export type DeletePlan =
	| { kind: 'refused' }
	| { kind: 'delete' }
	| { kind: 'move'; people: number; title: string; targets: { value: string; label: string }[] };

/** What deleting `key` needs: nothing, or a place to move the people on it (by name). */
export function deletePlan(list: StatusRow[], key: string): DeletePlan {
	const s = list.find((x) => x.code === key);
	if (!s || !s.deletable) return { kind: 'refused' };
	if (s.people <= 0) return { kind: 'delete' };
	return {
		kind: 'move',
		people: s.people,
		title: `Move its ${s.people} ${s.people === 1 ? 'person' : 'people'} to…`,
		targets: list.filter((x) => x.code !== key && !x.hidden).map((x) => ({ value: x.code, label: x.label }))
	};
}

export interface StatusDraft {
	label: string;
	short_code: string;
	lane: Lane;
	needs_follow_up: boolean;
	quick_button: boolean;
	hidden: boolean;
}

const clean = (name: string) => name.trim().replace(/\s+/g, ' ');

/** The body of `POST /api/sales/settings/statuses`. */
export function createBody(d: StatusDraft) {
	return { ...d, label: clean(d.label) };
}

/** The body of `PATCH /api/sales/settings/statuses/{key}`: only what changed. */
export function patchBody(before: StatusRow, d: StatusDraft): Partial<StatusDraft> {
	const out: Partial<StatusDraft> = {};
	if (clean(d.label) !== before.label) out.label = clean(d.label);
	if (d.short_code !== before.short_code) out.short_code = d.short_code;
	if (!before.system && d.lane !== before.lane) out.lane = d.lane;
	if (d.needs_follow_up !== before.needs_follow_up) out.needs_follow_up = d.needs_follow_up;
	if (d.quick_button !== before.quick_button) out.quick_button = d.quick_button;
	if (d.hidden !== before.hidden) out.hidden = d.hidden;
	return out;
}

/** The small line under a status's name: its code, then what is switched on. */
export function statusDetail(s: Pick<StatusRow, 'short_code' | 'needs_follow_up' | 'quick_button' | 'hidden'>): string {
	return [s.short_code, s.needs_follow_up && 'Needs a date', s.quick_button && 'Quick button', s.hidden && 'Hidden'].filter(Boolean).join(' · ');
}

/** The server's sentences for a refused status write (kept here: the shared message lists are
 *  another lane's). */
export const STATUS_MESSAGES: Record<string, string> = {
	invalid_code: 'Use 1 to 12 of A to Z, 0 to 9 and _.',
	code_taken: 'Another status already has that code.',
	invalid_status: 'Give the status a name of up to 40 characters.',
	too_many_quick_buttons: 'Six quick buttons at most. Turn one off first.',
	lane_fixed: 'The tool sets this status itself. Its stage stays.',
	system_status: 'The tool sets this status itself. Hide it instead.',
	move_to_required: 'Pick a status to move its people to.',
	invalid_move_to: 'Pick another status that is not hidden.',
	status_gone: 'That status was removed. Pick another.'
};

const LANE_NAME: Record<string, string> = { working: 'Working', meeting: 'Meeting', closed: 'Closed' };

/** What to ask before a lane change moves people with it; null when nothing moves. */
export function laneChangeAsk(
	before: Pick<StatusRow, 'lane' | 'people'>,
	lane: Lane
): { title: string; body: string; confirmLabel: string; cancelLabel: string } | null {
	if (lane === before.lane || before.people <= 0) return null;
	const n = before.people;
	const who = n === 1 ? '1 person is' : `${n} people are`;
	const moved = n === 1 ? 'Move 1 person' : `Move ${n} people`;
	return {
		title: `${moved} to ${LANE_NAME[lane] ?? lane}?`,
		body: `${who} on this status. They move to ${LANE_NAME[lane] ?? lane} with it.${lane === 'closed' ? ' Their follow-up dates are cleared.' : ''}`,
		confirmLabel: moved,
		cancelLabel: 'Cancel'
	};
}

/** What is switched on for a status, in words, without its code (the code has its own column). */
export function statusFlags(s: Pick<StatusRow, 'system' | 'needs_follow_up' | 'quick_button' | 'hidden'>): string {
	return [s.system && 'Built in', s.needs_follow_up && 'Needs a date', s.quick_button && 'Quick button', s.hidden && 'Hidden'].filter(Boolean).join(' · ');
}

/** The list in two groups: statuses a lead is worked in, and the closed or dead ends. Order inside each is kept. */
export function groupStatuses<T extends Pick<StatusRow, 'lane'>>(list: T[]): { active: T[]; closed: T[] } {
	return { active: list.filter((s) => s.lane !== 'closed'), closed: list.filter((s) => s.lane === 'closed') };
}

/** The six quick buttons in the order a rep sees them (the list's order). */
export function quickButtons<T extends Pick<StatusRow, 'quick_button'>>(list: T[]): T[] {
	return list.filter((s) => s.quick_button);
}

/** Why "Add" is off, or ''. */
export function quickAddWhy(count: number): string {
	return count >= MAX_QUICK ? 'All six are chosen. Remove one to add another.' : '';
}
