import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import type { components } from '$lib/api/schema';
import type { RepView } from '$lib/sales/day/types';
import { sentQuery } from '$lib/sales/sent-emails';
import type { PageServerLoad } from './$types';

/** Every email the reps sent: for the sales lead and Admin (`sales.see_all`); anyone else gets
 *  the not-found page. */
export const load: PageServerLoad = async ({ fetch, request, url }) => {
	const cookie = request.headers.get('cookie');
	const filters = sentQuery(url.searchParams);
	const [res, reps] = await Promise.all([
		api(fetch, `/api/sales/emails/sent?${filters}`, { cookie }),
		api(fetch, '/api/sales/reps', { cookie })
	]);
	if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname + url.search)}`);
	if (res.status === 404) error(404, 'Not found');
	if (!res.ok) error(500, 'Could not load the sent emails');
	return {
		sent: (await res.json()) as components['schemas']['SentList'],
		// Only feeds the Rep choice, so a failure leaves it empty.
		reps: reps.ok ? ((await reps.json()) as { reps: RepView[] }).reps : ([] as RepView[])
	};
};
