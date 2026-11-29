import { adminGet } from '$lib/admin/load';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type Role = components['schemas']['RoleView'];

export const load: PageServerLoad = async ({ fetch, request }) => {
	const roles = (await adminGet<Role[]>(fetch, request, '/api/admin/roles')) ?? [];
	return { roles: roles.filter((r) => r.side === 'studio') };
};
