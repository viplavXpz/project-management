import { error } from '@sveltejs/kit';
import type { PageServerLoad } from './$types';

/** How the studio checks and shares: for studio people only. A client gets the plain not-found page. */
export const load: PageServerLoad = async ({ parent }) => {
	const { me } = await parent();
	if (me?.side !== 'studio') error(404, 'Not found');
};
