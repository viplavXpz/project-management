import { adminGet } from '$lib/admin/load';
import type { ParkedPage, RepView } from '$lib/sales/day/types';
import type { PageServerLoad } from './$types';

/** Leads whose tries ran out (`sales.assign`; anyone else gets the not-found page), and the reps
 *  they can be brought back to. */
export const load: PageServerLoad = async ({ fetch, request, url, depends }) => {
	depends('app:sales_today');
	const cursor = url.searchParams.get('cursor');
	const path = cursor ? `/api/sales/parked?limit=50&cursor=${encodeURIComponent(cursor)}` : '/api/sales/parked?limit=50';
	const parked = await adminGet<ParkedPage>(fetch, request, path);
	const reps = await adminGet<{ reps: RepView[] }>(fetch, request, '/api/sales/reps', { optional: true });
	return { parked: parked!, reps: reps?.reps ?? [], paged: cursor !== null };
};
