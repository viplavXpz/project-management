/** Words for giving a sales role (Settings → Sales team). Pure, so the unit tests run it. */
import type { ConfirmRequest } from '$lib/ui/confirm.svelte';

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
