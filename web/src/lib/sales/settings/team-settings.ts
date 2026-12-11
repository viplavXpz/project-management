/** Words for Settings > Team. Pure, so the unit tests run it. */
export const roleLine = (p: { role_name?: string | null }): string => p.role_name ?? 'No role';

export function takesLeadsError(code: string): string {
	return code === 'move_leads_first'
		? 'Move their leads first, on the Team page (the row menu, Move their leads to…).'
		: 'Not saved. Try again.';
}
