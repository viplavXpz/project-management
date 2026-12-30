/**
 * Which roles the invite dialog offers, and whether the invite is a freelancer's.
 *
 * Choosing the Freelancer role does NOT narrow the list: the inviter can still move to Lead Artist or
 * Admin in one step. Only a person who must be a freelancer (an email outside the company domain)
 * gets the narrowed list, because the API only gives them a role limited to
 * their assigned projects (never Admin or Lead Artist).
 */
type RoleLike = {
	builtin_key?: string | null;
	project_scope?: string | null;
	caps_fixed: boolean;
};

export function inviteRoles<R extends RoleLike>(
	studioRoles: R[],
	picked: R | undefined,
	mustFreelance: boolean
): { offered: R[]; freelancer: boolean } {
	const offered = mustFreelance
		? studioRoles.filter((r) => r.project_scope === 'assigned' && !r.caps_fixed)
		: studioRoles;
	return {
		offered,
		freelancer: mustFreelance || picked?.builtin_key === 'freelancer'
	};
}

type Named = { id: string; name: string };
export type RoleOption = { value: string; label: string; hint?: string };

/**
 * The role list of the invite dialog: the studio roles offered, then the sales roles the inviter
 * may give (the API lists only those), each marked "Sales only": that person gets Sales and
 * nothing of the studio. Someone who must be a freelancer gets no sales role: sales staff sign in
 * with Google, so they need an address on the company domain.
 */
export function roleOptions(offered: Named[], salesRoles: Named[], mustFreelance: boolean): RoleOption[] {
	const studio = offered.map((r) => ({ value: r.id, label: r.name }));
	if (mustFreelance) return studio;
	return [...studio, ...salesRoles.map((r) => ({ value: r.id, label: r.name, hint: 'Sales only' }))];
}

/** What the invite dialog sends: a sales role goes to the sales invitation (name, email, role);
 *  a studio role to the studio invitation, with the WhatsApp number when one is given. */
export function inviteRequest(f: {
	name: string;
	email: string;
	phone: string;
	roleId: string;
	sales: boolean;
	freelancer: boolean;
	endsOn: string;
}): { path: string; body: Record<string, unknown> } {
	if (f.sales) {
		return {
			path: '/api/admin/invitations/sales',
			body: { display_name: f.name, email: f.email, role_id: f.roleId }
		};
	}
	return {
		path: '/api/admin/invitations/studio',
		body: {
			display_name: f.name,
			email: f.email,
			...(f.phone.trim() ? { phone: f.phone.trim() } : {}),
			role_id: f.roleId,
			is_freelancer: f.freelancer,
			...(f.freelancer && f.endsOn ? { access_ends_on: f.endsOn } : {})
		}
	};
}
