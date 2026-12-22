import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { errorText } from '$lib/admin/errors';
import type { PersonDetail, TimelinePage } from '$lib/sales/people/types';
import type { PageServerLoad } from './$types';

/** One lead: the details (with the brief's company, last call and sends) and the first page of the
 *  history. Anyone who may not see them gets the ordinary not-found page. A live hint about this
 *  person (a call, a note, a move) reloads it. The brief and Activity side by side want the wide
 *  page (up to 1,600 px). */
export const load: PageServerLoad = async ({ fetch, request, params, url, depends }) => {
	depends(`app:sales_person:${params.id}`);
	const cookie = request.headers.get('cookie');
	const [person, timeline] = await Promise.all([
		api(fetch, `/api/sales/people/${params.id}`, { cookie }),
		api(fetch, `/api/sales/people/${params.id}/timeline?limit=30`, { cookie })
	]);
	for (const r of [person, timeline]) {
		if (r.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname)}`);
		if (r.status === 404) error(404, 'Not found');
		if (!r.ok) error(500, await errorText(r));
	}
	const detail = (await person.json()) as PersonDetail;
	// A lead the caller booked but no longer holds has its own page, with nothing to press.
	if (detail.read_only) redirect(303, `/sales/booked/${params.id}`);
	return {
		person: detail,
		timeline: (await timeline.json()) as TimelinePage,
		width: 'table' as const
	};
};
