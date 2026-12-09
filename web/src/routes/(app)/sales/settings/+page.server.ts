import { error } from '@sveltejs/kit';
import type { PageServerLoad } from './$types';

/** Sales settings are for people who hold `sales.settings` (the sales lead and Admin); anyone
 *  else gets the ordinary not-found page. */
export const load: PageServerLoad = async ({ parent }) => {
	const { me } = await parent();
	if (!(me.sales_caps ?? []).includes('sales.settings')) error(404, 'Not found');
	return {};
};
