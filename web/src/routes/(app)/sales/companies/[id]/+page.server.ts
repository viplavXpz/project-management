import { redirect } from '@sveltejs/kit';
import type { PageServerLoad } from './$types';

/** The company page moved to `/companies/{id}` (one record from prospect to client). Old links and
 *  bookmarks land there, with their query string. */
export const load: PageServerLoad = ({ params, url }) => {
	redirect(308, `/companies/${encodeURIComponent(params.id)}${url.search}`);
};
