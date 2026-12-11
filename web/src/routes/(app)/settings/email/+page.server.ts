import { error } from '@sveltejs/kit';
import { usesSales } from '$lib/nav';
import type { PageServerLoad } from './$types';

/** Settings > You > Email and calendar: the person's own Google connection, for people in the sales
 *  area (`sales.use`, whose Google APIs these are: a rep connected from a lead's Email tab, the
 *  sales lead from Sales settings). Anyone else gets the ordinary not-found page. */
export const load: PageServerLoad = async ({ parent }) => {
	const { me } = await parent();
	if (!usesSales(me)) error(404, 'Not found');
	return { width: 'read' as const };
};
