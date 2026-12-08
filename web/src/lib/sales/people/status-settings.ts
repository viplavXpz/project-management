/** The rules of the status settings screen (design §6.2): reorder, the six quick buttons, a new
 *  status. Pure, so it runs in the unit tests; `StatusSettings.svelte` draws it. */
import type { Lane, StatusDef } from './types';

export const MAX_QUICK = 6;

/** A status as edited on the screen. */
export interface EditableStatus {
	code: string;
	label: string;
	lane: Lane;
	needs_follow_up: boolean;
	quick_button: boolean;
	hidden: boolean;
	builtin: boolean;
}

/** The built-in codes of the design: these are hidden, never deleted. */
export const BUILTIN_CODES = [
	'UNKNOWN', 'NC', 'CB', 'FU', 'FP', 'FOK', 'MB', 'DC', 'NR', 'MS', 'CO', 'NI', 'NNF', 'NS', 'IN',
	'IRRELEVANT', 'LO', 'UNFIT', 'RE', 'DC_IRRELEVANT', 'COLD'
];

export function editable(defs: StatusDef[]): EditableStatus[] {
	return [...defs]
		.sort((a, b) => a.position - b.position)
		.map((d) => ({
			code: d.code,
			label: d.label,
			lane: d.lane,
			needs_follow_up: d.needs_follow_up,
			quick_button: d.quick_button,
			hidden: d.hidden,
			builtin: BUILTIN_CODES.includes(d.code)
		}));
}

export function quickCount(list: EditableStatus[]): number {
	return list.filter((s) => s.quick_button).length;
}

/** Switching one more quick button on is refused at six. */
export function canMakeQuick(list: EditableStatus[], code: string): boolean {
	const s = list.find((x) => x.code === code);
	return !!s && (s.quick_button || quickCount(list) < MAX_QUICK);
}

/** A copy of the list with the status at `index` moved one place up (-1) or down (+1). */
export function move(list: EditableStatus[], index: number, by: -1 | 1): EditableStatus[] {
	const to = index + by;
	if (to < 0 || to >= list.length) return list;
	const next = [...list];
	[next[index], next[to]] = [next[to], next[index]];
	return next;
}

/** The code a new status gets from its name: capitals, digits and `_`, up to 20. */
export function codeFromName(name: string): string {
	const base = name
		.trim()
		.toUpperCase()
		.replace(/[^A-Z0-9]+/g, '_')
		.replace(/^_+|_+$/g, '')
		.slice(0, 20);
	return /^[A-Z]/.test(base) ? base : base ? `S_${base}`.slice(0, 20) : '';
}

export type AddError = 'name' | 'taken';

/** Add a custom status at the end; refuses an empty name or a code already in the list. */
export function add(
	list: EditableStatus[],
	name: string,
	lane: Lane
): { ok: true; list: EditableStatus[] } | { ok: false; error: AddError } {
	const label = name.trim().replace(/\s+/g, ' ');
	const code = codeFromName(label);
	if (!label || !code || label.length > 40) return { ok: false, error: 'name' };
	if (list.some((s) => s.code === code)) return { ok: false, error: 'taken' };
	return {
		ok: true,
		list: [
			...list,
			{ code, label, lane, needs_follow_up: false, quick_button: false, hidden: false, builtin: false }
		]
	};
}

/** The body of `PUT /api/sales/settings/statuses`; the array order is the display order. */
export function putBody(list: EditableStatus[]) {
	return {
		statuses: list.map((s) => ({
			code: s.code,
			label: s.label.trim().replace(/\s+/g, ' '),
			lane: s.builtin ? undefined : s.lane,
			needs_follow_up: s.needs_follow_up,
			quick_button: s.quick_button,
			hidden: s.hidden
		}))
	};
}

/** Why the list cannot be saved yet, or null. */
export function problem(list: EditableStatus[]): string | null {
	if (list.some((s) => !s.label.trim())) return 'Every status needs a name.';
	if (quickCount(list) > MAX_QUICK) return 'Only six statuses can be quick buttons.';
	return null;
}
