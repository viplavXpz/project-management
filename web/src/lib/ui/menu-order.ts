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
