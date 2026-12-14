import { error } from '@sveltejs/kit';
import { usesSales } from '$lib/nav';
import type { LayoutServerLoad } from './$types';

/** Sales settings are for people in the sales area (`sales.use`, the gate of `/sales`, where these
 *  pages were) who hold `sales.settings` (the sales lead and Admin); anyone else gets the ordinary
 *  not-found page. */
export const load: LayoutServerLoad = async ({ parent }) => {
	const { me } = await parent();
	if (!usesSales(me)) error(404, 'Not found');
	if (!(me.sales_caps ?? []).includes('sales.settings')) error(404, 'Not found');
	return {};
};
