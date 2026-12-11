import { error, redirect } from '@sveltejs/kit';
import { adminAccess, firstAdminPage } from '$lib/admin/access';
import { oldSettingsAddress } from '$lib/shell/items';
import type { PageServerLoad } from './$types';

/** Every old admin address (`/admin` and below): 308 to its new Settings address with its sub-path
 *  and query string, for good (UI redesign, "Settings at its own addresses"; links in messages
 *  already sent). For everyone: the new page decides who may see it, and answers Not found, with
 *  the shell and a way out, to anyone else. An address the old area never had stays Not found.
 *
 *  A bare `/admin` is an old bookmark of the admin area (ruling R32): it opens the person's first
 *  admin page at its new address, as it did (People for an Admin, Clients for a Lead Artist, …),
 *  else `/settings`. That answer depends on the person, so it is a 307, as `/admin` was, never a
 *  permanent redirect a browser would keep for the next person. */
export const load: PageServerLoad = async ({ url, parent }) => {
	if (url.pathname === '/admin') {
		const { me } = await parent();
		redirect(307, (firstAdminPage(adminAccess(me.studio_caps)) ?? oldSettingsAddress('/admin')!) + url.search);
	}
	const to = oldSettingsAddress(url.pathname);
	if (!to) error(404, 'Not found');
	redirect(308, to + url.search);
};
