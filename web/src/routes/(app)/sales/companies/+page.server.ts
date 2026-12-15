import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { errorText } from '$lib/admin/errors';
import type { components } from '$lib/api/schema';
import { loadViews } from '$lib/sales/companies/table/views-api';
import type { PageServerLoad } from './$types';

/**
 * Companies: a table that reads its own rows, a page at a time, in the browser. The load only
 * checks the caller may be here (sign-in, Not found), and reads what the page draws before its
 * first row: the saved views, and, for the sales lead and Admin, the possible duplicates.
 * A server without views (the previous API) answers `views: null` and the page draws no switcher.
 */
export const load: PageServerLoad = async ({ fetch, request, url, parent }) => {
	const cookie = request.headers.get('cookie');
	const { me } = await parent();
	const seeAll = (me?.sales_caps ?? []).includes('sales.see_all');
	const [probe, views, dupes] = await Promise.all([
		api(fetch, '/api/sales/companies?limit=1', { cookie }),
		loadViews(fetch, cookie).catch((e: unknown) => error(500, e instanceof Error ? e.message : 'The views could not be read. Try again.')),
		seeAll ? api(fetch, '/api/companies/duplicates', { cookie }).catch(() => null) : Promise.resolve(null)
	]);
	if (probe.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname + url.search)}`);
	if (probe.status === 404) error(404, 'Not found');
	if (!probe.ok) error(500, await errorText(probe));
	return {
		// Asks the layout for the table width (1,600 px).
		width: 'table' as const,
		views,
		duplicates: dupes && dupes.ok ? ((await dupes.json()) as components['schemas']['Duplicates']).groups : []
	};
};
