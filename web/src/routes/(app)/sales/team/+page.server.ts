import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import type { BoardResponse } from '$lib/sales/lead/board';
import type { CoverView, RepView } from '$lib/sales/day/types';
import type { PageServerLoad } from './$types';

/** The team: for the sales lead and Admin (`sales.see_all`); anyone else gets the not-found page.
 *  The board refreshes itself on a live hint (at most every 10 seconds); the reps (for the cover
 *  and move dialogs) and the cover list load with the page and again after a change
 *  (`app:sales_team`). */
export const load: PageServerLoad = async ({ fetch, request, url, depends }) => {
	depends('app:sales_team');
	const cookie = request.headers.get('cookie');
	const [res, reps, covers] = await Promise.all([
		api(fetch, '/api/sales/board', { cookie }),
		api(fetch, '/api/sales/reps', { cookie }),
		api(fetch, '/api/sales/cover', { cookie })
	]);
	if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname)}`);
	if (res.status === 404) error(404, 'Not found');
	if (!res.ok) error(500, 'Could not load the team board');
	return {
		board: (await res.json()) as BoardResponse,
		// The board is the page; the rest only feeds the menus, so a failure leaves them empty.
		reps: reps.ok ? ((await reps.json()) as { reps: RepView[] }).reps : ([] as RepView[]),
		covers: covers.ok ? ((await covers.json()) as { covers: CoverView[] }).covers : ([] as CoverView[])
	};
};
