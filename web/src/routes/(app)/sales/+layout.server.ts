import { error } from '@sveltejs/kit';
import { usesSales } from '$lib/nav';
import type { LayoutServerLoad } from './$types';

/** The old Sales settings addresses' redirect route: it answers for everyone, so the gate below
 *  must not run before it (the new page decides who may see it). */
const OLD_SETTINGS = '/(app)/sales/settings/[...rest]';

/** The sales area exists only for people who use it (`sales.use`); for anyone else it is the
 *  ordinary not-found page, like any page they may not see. */
export const load: LayoutServerLoad = async ({ parent, route }) => {
	if (route.id === OLD_SETTINGS) return {};
	const { me } = await parent();
	if (!usesSales(me)) error(404, 'Not found');
	return {};
};
