/**
 * Role changes on the People list (critique S13): raising someone to Lead Artist or Admin asks first,
 * lowering a role or leaving it as it is acts at once with Undo. Pure, so it is unit-tested.
 */
import type { components } from '$lib/api/schema';

type Role = components['schemas']['RoleView'];
type RoleLike = Pick<Role, 'name' | 'caps' | 'builtin_key' | 'project_scope'> & { area?: string | null };

/** Permissions that open the Admin area: any one a role gains is a widening of access. */
const ADMIN_CAPS = ['users.manage', 'roles.manage', 'settings.manage', 'audit.view', 'preview_as.use'];

/** Whether giving `to` to someone who holds `from` widens what they can see or do in a way that
 *  asks first: Lead Artist or Admin, or any Admin-area permission they did not have. */
export function raisesAccess(from: RoleLike | null | undefined, to: RoleLike): boolean {
	// A sales role opens Sales only: it takes studio access away, it never widens it.
	if (to.area === 'sales') return false;
	// The Admin role holds everything: nothing is above it.
	if (from?.builtin_key === 'admin') return false;
	const had = new Set(from?.caps ?? []);
	const gains = to.caps.filter((c) => !had.has(c));
	if (gains.length === 0 && (from?.project_scope ?? 'assigned') === (to.project_scope ?? 'assigned')) return false;
	if (to.builtin_key === 'admin' || to.builtin_key === 'lead') return from?.builtin_key !== to.builtin_key;
	if (gains.some((c) => ADMIN_CAPS.includes(c))) return true;
	return from?.project_scope !== 'all' && to.project_scope === 'all';
}

/** The sentence in the question: what the person will be able to do. */
export function raiseSentence(person: string, to: RoleLike): string {
	if (to.builtin_key === 'admin') {
		return `${person} will see people, health and the audit log, and can erase personal data.`;
	}
	if (to.builtin_key === 'lead') {
		return `${person} will see every project and the schedule, and can share with clients and record their answers.`;
	}
	const admin = to.caps.filter((c) => ADMIN_CAPS.includes(c)).length;
	return admin > 0
		? `${person} will get access to more of Settings (people, roles, health or the audit log).`
		: `${person} will see every project.`;
}

/** The rights a role has when it has any of these ticked that open the Admin area (the same list as above). */
export const ADMIN_LEVEL: readonly string[] = ADMIN_CAPS;

/** The Admin-level rights in `now` that were not in `before`. */
export function adminCapsGained(before: readonly string[], now: readonly string[]): string[] {
	const had = new Set(before);
	return now.filter((c) => ADMIN_CAPS.includes(c) && !had.has(c));
}

/** The keys whose box is different from `before` (turned on or off). */
export function changedCaps(before: readonly string[], now: readonly string[]): string[] {
	const a = new Set(before);
	const b = new Set(now);
	return [...new Set([...before, ...now])].filter((c) => a.has(c) !== b.has(c));
}
