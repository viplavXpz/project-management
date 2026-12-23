/** Words for Settings > Team. Pure, so the unit tests run it. */
export const roleLine = (p: { role_name?: string | null }): string => p.role_name ?? 'No role';

/** Said on the row when "Takes leads" off is refused because they still own leads (1.3). */
export function refusedLine(name: string, open?: number | null): string {
	const owns = open ? `${open === 1 ? '1 open lead' : `${open} open leads`}` : 'open leads';
	return `${name} still owns ${owns}, so they keep taking leads. Move them first.`;
}

export function takesLeadsError(code: string): string {
	return code === 'move_leads_first'
		? 'Move their leads first, on the Team board (the row menu, Move their leads to…).'
		: 'Not saved. Try again.';
}

type Who = { role_area?: string | null; takes_leads?: boolean | null };

/** The sales team (people with a sales role, and Admins who take leads) and everyone else in the studio. */
export function splitTeam<T extends Who>(people: T[]): { sales: T[]; others: T[] } {
	const sales = people.filter((p) => p.role_area === 'sales' || p.takes_leads === true);
	return { sales, others: people.filter((p) => !sales.includes(p)) };
}

/** What a row of the sales team says about taking leads: a sales role takes them by role; an Admin has a switch. */
export function takesLine(p: Who): string {
	if (p.takes_leads !== undefined && p.takes_leads !== null) return '';
	return p.role_area === 'sales' ? 'Takes leads (by role)' : '';
}

/** The closer line under the team, one closer per market. */
export function closerLine(india: string | null, international: string | null): string {
	return `Closer after a meeting: India: ${india ?? 'nobody'} · International: ${international ?? 'nobody'}`;
}
