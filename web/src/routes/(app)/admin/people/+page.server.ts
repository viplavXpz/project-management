import { adminGet } from '$lib/admin/load';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type User = components['schemas']['AdminUserView'];
type Role = components['schemas']['RoleView'];

export const load: PageServerLoad = async ({ fetch, request }) => {
	const users = (await adminGet<User[]>(fetch, request, '/api/admin/users')) ?? [];
	// Roles need a different permission: an Admin who can only manage users still sees people.
	const roles = await adminGet<Role[]>(fetch, request, '/api/admin/roles', { optional: true });
	return {
		users,
		roles: (roles ?? []).filter((r) => r.side === 'studio'),
		// The invite screen needs the roles list (roles.manage): offer it only when it will open.
		canInvite: roles !== null
	};
};
