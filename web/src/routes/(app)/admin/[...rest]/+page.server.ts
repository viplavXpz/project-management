import { error, redirect } from '@sveltejs/kit';
import { oldSettingsAddress } from '$lib/shell/items';
import type { PageServerLoad } from './$types';

/** Every old admin address (`/admin` and below): 308 to its new Settings address with its sub-path
 *  and query string, for good (UI redesign, "Settings at its own addresses"; links in messages
 *  already sent). For everyone: the new page decides who may see it, and answers Not found, with
 *  the shell and a way out, to anyone else. An address the old area never had stays Not found. */
export const load: PageServerLoad = ({ url }) => {
	const to = oldSettingsAddress(url.pathname);
	if (!to) error(404, 'Not found');
	redirect(308, to + url.search);
};
