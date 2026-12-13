import { adminGet } from '$lib/admin/load';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type User = components['schemas']['AdminUserView'];
type Role = components['schemas']['RoleView'];
type SalesRoles = components['schemas']['SalesInviteRoles'];

export const load: PageServerLoad = async ({ fetch, request }) => {
	const users = (await adminGet<User[]>(fetch, request, '/api/admin/users')) ?? [];
	// Roles need a different permission: an Admin who can only manage users still sees people.
	const roles = await adminGet<Role[]>(fetch, request, '/api/admin/roles', { optional: true });
	// The sales roles this Admin may give a new sales-only person (none without their capabilities).
	const sales = roles === null ? null : await adminGet<SalesRoles>(fetch, request, '/api/admin/invitations/sales-roles', { optional: true });
	return {
		users,
		roles: (roles ?? []).filter((r) => r.side === 'studio'),
		salesRoles: sales?.roles ?? [],
		// The invite screen needs the roles list (roles.manage): offer it only when it will open.
		canInvite: roles !== null,
		// A settings list is 56 rem wide (the layout's rule), so a row stays readable on a wide monitor.
		width: 'list' as const
	};
};
