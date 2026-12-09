import { error } from '@sveltejs/kit';
import { usesSales } from '$lib/nav';
import type { LayoutServerLoad } from './$types';

/** The sales area exists only for people who use it (`sales.use`); for anyone else it is the
 *  ordinary not-found page, like any page they may not see. */
export const load: LayoutServerLoad = async ({ parent }) => {
	const { me } = await parent();
	if (!usesSales(me)) error(404, 'Not found');
	return {};
};
