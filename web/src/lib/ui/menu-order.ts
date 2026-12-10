import type { MenuEntry } from './types';

/** Dangerous items last, after one line. Other items and their separators keep their order. */
export function dangerLast(items: MenuEntry[]): MenuEntry[] {
	const isDanger = (i: MenuEntry) => 'danger' in i && !!i.danger;
	const danger = items.filter(isDanger);
	const rest = items.filter((i) => !isDanger(i));
	while (rest.at(-1)?.type === 'separator') rest.pop();
	if (!danger.length) return rest;
	return rest.length ? [...rest, { type: 'separator' }, ...danger] : danger;
}

/**
 * "Move up" and "Move down" for the "…" menu of a row in any ordered list (never a pair of Up and
 * Down buttons). `onmove(-1)` moves the row one place up, `onmove(1)` one place down; the first row
 * has no "Move up" and the last no "Move down".
 *
 * ```svelte
 * <OverflowMenu label="More for {name}" items={[...moveEntries(i, rows.length, (by) => move(i, by)), ...others]} />
 * ```
 */
export function moveEntries(index: number, count: number, onmove: (by: -1 | 1) => void): MenuEntry[] {
	return [
		{ label: 'Move up', disabled: index <= 0, onselect: () => onmove(-1) },
		{ label: 'Move down', disabled: index >= count - 1, onselect: () => onmove(1) }
	];
}
