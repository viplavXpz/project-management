import { error, redirect } from '@sveltejs/kit';
import { adminAccess, firstAdminPage } from '$lib/admin/access';
import type { PageServerLoad } from './$types';

/** `/admin` opens the first admin screen this person may use. */
export const load: PageServerLoad = async ({ parent }) => {
	const { me } = await parent();
	const first = firstAdminPage(adminAccess(me.studio_caps));
	if (!first) error(404, 'Not found');
	redirect(307, first);
};
