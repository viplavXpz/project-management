import { adminGet } from '$lib/admin/load';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type Role = components['schemas']['RoleView'];

export const load: PageServerLoad = async ({ fetch, request, url }) => {
	const roles = (await adminGet<Role[]>(fetch, request, '/api/admin/roles')) ?? [];
	const side = url.searchParams.get('side') === 'client' ? 'client' : 'studio';
	return { side, roles: roles.filter((r) => r.side === side), width: 'list' as const };
};
