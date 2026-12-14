import { error } from '@sveltejs/kit';
import { adminAccess, firstAdminPage } from '$lib/admin/access';
import type { LayoutServerLoad } from './$types';

/** Settings' Studio and System pages (People, Roles, Clients, Calendar, Health, AI helper, Audit:
 *  the former admin area) exist only for people who may open at least one of them; for everyone
 *  else they are the plain not-found page, as before the move. (The API enforces the same rules;
 *  this keeps the screens out of sight.) The `(admin)` group only holds this gate: the addresses
 *  are `/settings/<page>`. */
export const load: LayoutServerLoad = async ({ parent }) => {
	const { me } = await parent();
	const access = adminAccess(me.studio_caps);
	if (!firstAdminPage(access)) error(404, 'Not found');
	return { access };
};
