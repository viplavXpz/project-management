import { error } from '@sveltejs/kit';
import { adminAccess, firstAdminPage } from '$lib/admin/access';
import type { LayoutServerLoad } from './$types';

/** The admin area exists only for people who may open at least one of its screens; for everyone
 *  else it is the plain not-found page. (The API enforces the same rules; this keeps the screens
 *  out of sight.) */
export const load: LayoutServerLoad = async ({ parent }) => {
	const { me } = await parent();
	const access = adminAccess(me.studio_caps);
	if (!firstAdminPage(access)) error(404, 'Not found');
	return {
		canManageUsers: access.people,
		canManageRoles: access.roles,
		canManageClients: access.clients,
		canManageCalendar: access.calendar,
		canManageJobs: access.jobs,
		canSeeNotifications: access.notifications,
		canViewAudit: access.audit,
		canSeeSystem: access.system
	};
};
