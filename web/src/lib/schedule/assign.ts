/**
 * The person part of the Change dialog (Plan 5 C-5), without the browser. A milestone with one
 * person or none has one picker whose empty choice means "no one". A milestone with several has
 * "Replace [one of them] with [picker]": the picker starts empty (nothing chosen is no change),
 * leaves out the people already on it, and "no one" is a choice of its own.
 */
import type { SchedulePerson } from './types';

/** The "No one" choice when several people are assigned ('' there means "not chosen yet"). */
export const NONE_MANY = '__none__';

export interface Choice {
	value: string;
	label: string;
}

/** The people work can go to today (access not ended), minus `exclude` (several people: the ones already on it), after "No one". */
export function replacementOptions(
	people: Pick<SchedulePerson, 'id' | 'name' | 'access_ends_on'>[],
	exclude: readonly string[],
	today: string,
	/** Always offered (the person it is already with, even if their access has ended). */
	keep = ''
): Choice[] {
	const none = exclude.length > 0 ? NONE_MANY : '';
	return [
		{ value: none, label: 'No one (unassigned)' },
		...people
			.filter((p) => !exclude.includes(p.id) && (!p.access_ends_on || p.access_ends_on >= today || p.id === keep))
			.map((p, i) => ({ value: p.id, label: p.name ?? `Person ${i + 1}` }))
	];
}

/** The assignee change the dialog asks for, or `null` when it asks for none. */
export function assigneeChange(a: {
	/** The current assignees. */
	people: readonly string[];
	/** With several: which one the picker replaces. */
	replacing: string;
	/** The picker's value. */
	to: string;
}): { from: string | null; to: string | null } | null {
	if (a.people.length > 1) {
		if (a.to === '') return null;
		const to = a.to === NONE_MANY ? null : a.to;
		if (to !== null && a.people.includes(to)) return null;
		return { from: a.replacing || null, to };
	}
	const from = a.people[0] ?? null;
	const to = a.to === '' ? null : a.to;
	return to === from ? null : { from, to };
}
