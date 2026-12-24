/** The lead's Edit dialog (UI audit, 23 Dec): plain fields saved together by Save details. Pure, so
 *  it runs in the unit tests; `PersonHeader.svelte` draws it. */

type Fields = Record<string, string | boolean>;

const norm = (v: string | boolean) => (typeof v === 'string' ? v.trim() : v);

/** What Save details sends: each field that differs from what was saved, trimmed. A time zone
 *  or a country is chosen from the list, so one taken away is never sent empty. */
export function fieldChanges<T extends Fields>(draft: T, saved: T): Partial<T> {
	const changes: Partial<T> = {};
	for (const k of Object.keys(draft) as (keyof T & string)[]) {
		const value = norm(draft[k]);
		if (value === norm(saved[k])) continue;
		if ((k === 'time_zone' || k === 'country') && !value) continue;
		changes[k] = value as T[keyof T & string];
	}
	return changes;
}

/** The dialog holds unsaved work (round 2, 24 Dec: Escape, Back or Cancel threw typed details and
 *  the "Do not contact" switch away with no question): Save details would send something. */
export function fieldsDirty<T extends Fields>(draft: T, saved: T): boolean {
	return Object.keys(fieldChanges(draft, saved)).length > 0;
}
