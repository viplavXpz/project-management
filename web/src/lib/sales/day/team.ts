/** The Team page's row menu. Pure, so the unit tests run it. */
import type { MenuEntry } from '$lib/ui/types';
import { repHref } from '../lead/board';

/**
 * The "…" menu of a row on the Team page: cover for leave, move their leads, open their day.
 * The same three for every person; sales roles are changed in Settings > People, never here.
 */
export function teamMenu(
	rep: { rep_id: string; name: string },
	act: { cover: (repId: string) => void; move: (repId: string) => void }
): MenuEntry[] {
	return [
		{ label: 'Cover for leave', onselect: () => act.cover(rep.rep_id) },
		{ label: 'Move their leads to…', onselect: () => act.move(rep.rep_id) },
		{ label: 'Open their day', href: repHref(rep) }
	];
}
