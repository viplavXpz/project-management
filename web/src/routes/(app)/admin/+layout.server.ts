import { error } from '@sveltejs/kit';
import type { LayoutServerLoad } from './$types';

/** The admin area exists only for people who may manage users, roles or settings; for everyone
 *  else it is the plain not-found page. (The API enforces the same rules; this keeps the screens
 *  out of sight.) */
export const load: LayoutServerLoad = async ({ parent }) => {
	const { me } = await parent();
	const has = (cap: string) => me.studio_caps.includes(cap);
	const may = has('users.manage') || has('roles.manage') || has('settings.manage');
	if (!may) error(404, 'Not found');
	return {
		canManageUsers: has('users.manage'),
		canManageRoles: has('roles.manage'),
		canManageClients: has('project.create'),
		canManageCalendar: has('settings.manage')
	};
};
