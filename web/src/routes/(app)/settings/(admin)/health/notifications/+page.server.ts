import { redirect } from '@sveltejs/kit';
import type { PageServerLoad } from './$types';

/** Health is one page (ruling R3): this part's address (old `/admin/notifications`, and links the
 *  notifier wrote) opens Health at its section, with any query string kept. */
export const load: PageServerLoad = ({ url }) => redirect(308, `/settings/health${url.search}#notifications`);
