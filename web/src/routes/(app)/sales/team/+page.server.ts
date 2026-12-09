import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import type { BoardResponse } from '$lib/sales/lead/board';
import type { PageServerLoad } from './$types';

/** The team board: for the sales lead and Admin (`sales.see_all`); anyone else gets the not-found
 *  page. It refreshes itself on a live hint (at most every 10 seconds), so it declares no
 *  `depends()` key of its own. */
export const load: PageServerLoad = async ({ fetch, request, url }) => {
	const res = await api(fetch, '/api/sales/board', { cookie: request.headers.get('cookie') });
	if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname)}`);
	if (res.status === 404) error(404, 'Not found');
	if (!res.ok) error(500, 'Could not load the team board');
	return { board: (await res.json()) as BoardResponse };
};
