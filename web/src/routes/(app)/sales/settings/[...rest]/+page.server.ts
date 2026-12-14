import { error, redirect } from '@sveltejs/kit';
import { oldSettingsAddress } from '$lib/shell/items';
import type { PageServerLoad } from './$types';

/** Every old Sales settings address (`/sales/settings` and below): 308 to `/settings/sales/…` with
 *  its sub-path and query string, for good, for everyone (the new page decides who may see it;
 *  `sales/+layout.server.ts` lets this route through). One exception (ruling R2): a person who
 *  left for Google before the release comes back to `/sales/settings/email?google=…`; their
 *  connection lives at `/settings/email` now, so the email section with any query goes there. */
export const load: PageServerLoad = ({ url }) => {
	if (url.pathname === '/sales/settings/email' && url.search) redirect(308, `/settings/email${url.search}`);
	const to = oldSettingsAddress(url.pathname);
	if (!to) error(404, 'Not found');
	redirect(308, to + url.search);
};
