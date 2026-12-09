import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { errorText } from '$lib/admin/errors';
import type { PersonDetail, TimelinePage } from '$lib/sales/people/types';
import type { PageServerLoad } from './$types';

/** One person: the details and the first page of the timeline. Anyone who may not see them gets
 *  the ordinary not-found page. A live hint about this person (a call, a note, a move) reloads it. */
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
	return {
		person: (await person.json()) as PersonDetail,
		timeline: (await timeline.json()) as TimelinePage
	};
};
