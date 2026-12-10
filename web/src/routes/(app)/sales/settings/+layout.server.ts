import { error } from '@sveltejs/kit';
import type { LayoutServerLoad } from './$types';

/** Sales settings are for people who hold `sales.settings` (the sales lead and Admin); anyone
 *  else gets the ordinary not-found page. */
export const load: LayoutServerLoad = async ({ parent }) => {
	const { me } = await parent();
	if (!(me.sales_caps ?? []).includes('sales.settings')) error(404, 'Not found');
	return {};
};
