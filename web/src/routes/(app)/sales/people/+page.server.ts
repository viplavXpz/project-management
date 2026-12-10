import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { errorText } from '$lib/admin/errors';
import { fromQuery, toApiQuery } from '$lib/sales/people/filters';
import type { PersonPage, StatusesResponse } from '$lib/sales/people/types';
import type { PageServerLoad } from './$types';

/** People: the rep's own list (the sales lead's: everyone's), filtered by the address. */
export const load: PageServerLoad = async ({ fetch, request, url, depends }) => {
	depends('app:sales_today');
	const cookie = request.headers.get('cookie');
	const filters = fromQuery(url.searchParams);
	const [people, statuses] = await Promise.all([
		api(fetch, `/api/sales/people?${toApiQuery(filters)}`, { cookie }),
		api(fetch, '/api/sales/statuses', { cookie })
	]);
	for (const r of [people, statuses]) {
		if (r.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname + url.search)}`);
		if (r.status === 404) error(404, 'Not found');
		if (!r.ok) error(500, await errorText(r));
	}
	return {
		// The countries in use (the server's list, when it sends one); until then the list shows the
		// countries of the people loaded.
		countries: undefined as string[] | undefined,
		filters,
		page: (await people.json()) as PersonPage,
		statuses: ((await statuses.json()) as StatusesResponse).statuses
	};
};
