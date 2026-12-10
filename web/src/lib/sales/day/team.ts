/** Words for giving a sales role (Settings → Sales team). Pure, so the unit tests run it. */
import type { ConfirmRequest } from '$lib/ui/confirm.svelte';
import type { MenuEntry } from '$lib/ui/types';
import { repHref } from '../lead/board';

export const ROLES = [
	{ value: '', label: 'None' },
	{ value: 'sales_rep', label: 'Sales rep' },
	{ value: 'sales_lead', label: 'Sales lead' }
];

const labelOf = (value: string) => ROLES.find((r) => r.value === value)?.label ?? 'None';

/** What to ask before changing someone's sales role, or null when nothing changes. A role is
 *  a deliberate grant (design §5): it is never given by a stray arrow key. */
export function roleConfirm(name: string, from: string, to: string): ConfirmRequest | null {
	if (from === to) return null;
	if (!to) {
		return {
			title: `Take away ${name}’s sales role?`,
			body: 'They can no longer open the sales area.',
			confirmLabel: 'Take it away',
			cancelLabel: 'Keep it'
		};
	}
	const label = labelOf(to);
	return {
		title: `Make ${name} ${label}?`,
		body: to === 'sales_lead' ? 'A Sales lead sees every sales record.' : 'A Sales rep sees only their own people.',
		confirmLabel: `Make ${label}`,
		cancelLabel: 'Cancel'
	};
}

/**
 * The "…" menu of a row on the Team page: cover for leave, move their leads, open their day.
 * The same three for every person; sales roles are changed in Admin > People, never here.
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
