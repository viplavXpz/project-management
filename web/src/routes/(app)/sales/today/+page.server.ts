import { adminGet } from '$lib/admin/load';
import type { Today } from '$lib/sales/day/types';
import type { PageServerLoad } from './$types';

/** Today, worked out by the API when the page opens; refreshed by the `sales_today` live hint
 *  (only this is read again: the statuses, choices and views are the layout's). `?rep=<id>` is
 *  the sales lead's read-only view of a rep's day (the API answers 404 to anyone else). */
export const load: PageServerLoad = async ({ fetch, request, url, depends, parent }) => {
	depends('app:sales_today');
	const { me } = await parent();
	const rep = url.searchParams.get('rep');
	const other = rep && rep !== me.user_id ? rep : null;
	const path = other ? `/api/sales/today?rep_id=${encodeURIComponent(other)}` : '/api/sales/today';
	const today = await adminGet<Today>(fetch, request, path);
	// A table page: the wide layout.
	return { today: today!, viewing: other !== null, width: 'table' as const };
};
