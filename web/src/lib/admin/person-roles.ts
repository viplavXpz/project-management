/**
 * The Role list of Settings > People and the invite dialog. A person holds one role: a studio role
 * or a sales role (Sales rep, Sales lead), changed in the same dropdown.
 */
type RoleLike = { id: string; name: string; side: string; area?: string | null };

/**
 * The roles offered for one person: studio and sales roles in one list, their current role always
 * in it. A freelancer is never offered a sales role. `within` is the viewer's own limit (nobody
 * gives a role beyond their own).
 */
export function personRoleChoices(
	roles: RoleLike[],
	person: { role_id?: string | null; is_freelancer: boolean },
	within: (roleId: string) => boolean
): { value: string; label: string }[] {
	return roles
		.filter((r) => r.side === 'studio')
		.filter((r) => r.id === person.role_id || (!(person.is_freelancer && r.area === 'sales') && within(r.id)))
		.map((r) => ({ value: r.id, label: r.name }));
}

/** The invite dialog's studio list: the sales roles it may give come from their own list. */
export function studioAreaRoles<R extends RoleLike>(roles: R[]): R[] {
	return roles.filter((r) => r.side === 'studio' && (r.area ?? 'studio') === 'studio');
}

/** Where "Move their leads first" can take the viewer: the Sales team page, if they may open it. */
export function teamLinkFor(code: string | null | undefined, salesCaps: string[]): string | null {
	return code === 'move_leads_first' && salesCaps.includes('sales.settings') ? '/sales/team' : null;
}
