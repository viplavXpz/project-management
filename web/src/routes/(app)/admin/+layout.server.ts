import { error } from '@sveltejs/kit';
import type { LayoutServerLoad } from './$types';

/** The admin area exists only for people who may manage users or roles; for everyone else it
 *  is the plain not-found page. (The API enforces the same rule; this keeps the screens out
 *  of sight.) */
export const load: LayoutServerLoad = async ({ parent }) => {
	const { me } = await parent();
	const may = me.studio_caps.includes('users.manage') || me.studio_caps.includes('roles.manage');
	if (!may) error(404, 'Not found');
	return {
		canManageUsers: me.studio_caps.includes('users.manage'),
		canManageRoles: me.studio_caps.includes('roles.manage')
	};
};
