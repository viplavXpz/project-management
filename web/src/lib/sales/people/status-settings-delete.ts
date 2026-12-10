/** Deleting and adding a status (Part 2). Pure; `StatusSettings.svelte` draws it. */
import { codeProblem } from './status-settings-code';
import type { EditableStatus } from './status-settings';
import type { Lane } from './types';

/** The six the tool sets by itself: they can be renamed, re-coded and hidden, never deleted. */
export const SYSTEM_CODES = ['UNKNOWN', 'NR', 'RE', 'NNF', 'MS', 'CO'];

export const isSystem = (code: string): boolean => SYSTEM_CODES.includes(code);

export type DeletePlan =
	| { kind: 'refused' }
	| { kind: 'delete' }
	| { kind: 'move'; people: number; title: string; targets: { value: string; label: string }[] };

/** What deleting `code` needs: nothing, or a place to move the `people` on it (by name). */
export function deletePlan(list: EditableStatus[], code: string, people: number): DeletePlan {
	if (isSystem(code)) return { kind: 'refused' };
	if (people <= 0) return { kind: 'delete' };
	return {
		kind: 'move',
		people,
		title: `Move its ${people} ${people === 1 ? 'person' : 'people'} to…`,
		targets: list.filter((s) => s.code !== code).map((s) => ({ value: s.code, label: s.label }))
	};
}

/** A new status at the end, with the code the person chose (suggested from the name). */
export function addStatus(
	list: EditableStatus[],
	input: { name: string; code: string; lane: Lane }
): { ok: true; list: EditableStatus[] } | { ok: false; error: string } {
	const label = input.name.trim().replace(/\s+/g, ' ');
	if (!label || label.length > 40) return { ok: false, error: 'Give the new status a name of up to 40 characters.' };
	const problem = codeProblem(input.code, list.map((s) => s.code));
	if (problem) return { ok: false, error: problem };
	return {
		ok: true,
		list: [...list, { code: input.code, label, lane: input.lane, needs_follow_up: false, quick_button: false, hidden: false, builtin: false }]
	};
}

/** The small line under a status's name: its code, then what is switched on. */
export function statusDetail(s: EditableStatus): string {
	return [s.code, s.needs_follow_up && 'Needs a date', s.quick_button && 'Quick button', s.hidden && 'Hidden'].filter(Boolean).join(' · ');
}
