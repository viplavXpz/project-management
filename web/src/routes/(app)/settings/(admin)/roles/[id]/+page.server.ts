import { error } from '@sveltejs/kit';
import { adminGet } from '$lib/admin/load';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type Role = components['schemas']['RoleView'];
type Catalogue = components['schemas']['CapabilitiesResponse'];

/** `/settings/roles/new?side=client[&copy_from=<id>]` creates a role; any other id edits one. */
export const load: PageServerLoad = async ({ fetch, request, params, url }) => {
	const [roles, catalogue] = await Promise.all([
		adminGet<Role[]>(fetch, request, '/api/admin/roles'),
		adminGet<Catalogue>(fetch, request, '/api/admin/capabilities')
	]);
	if (!roles || !catalogue) error(500, 'Could not load this page');

	if (params.id === 'new') {
		const side = url.searchParams.get('side') === 'client' ? 'client' : 'studio';
		const source = roles.find((r) => r.id === url.searchParams.get('copy_from') && r.side === side && r.area !== 'sales');
		return {
			mode: 'new' as const,
			side,
			groups: catalogue[side],
			role: null,
			initial: {
				name: source ? `Copy of ${source.name}` : '',
				scope: source?.project_scope ?? 'assigned',
				caps: source?.caps ?? []
			}
		};
	}

	const role = roles.find((r) => r.id === params.id);
	if (!role) error(404, 'Not found');
	return {
		mode: 'edit' as const,
		side: role.side as 'studio' | 'client',
		groups: catalogue[role.side as 'studio' | 'client'],
		role,
		initial: { name: role.name, scope: role.project_scope ?? 'assigned', caps: role.caps }
	};
};
