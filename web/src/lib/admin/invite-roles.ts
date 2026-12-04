/**
 * Which roles the invite dialog offers, and whether the invite is a freelancer's.
 *
 * Choosing the Freelancer role does NOT narrow the list: the inviter can still move to Lead or
 * Admin in one step. Only a person who must be a freelancer (a phone number, or an email outside
 * the company domain) gets the narrowed list, because the API only gives them a role limited to
 * their assigned projects (never Admin or Lead).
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
