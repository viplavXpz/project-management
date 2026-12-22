import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { errorText } from '$lib/admin/errors';
import type { PersonDetail, TimelinePage } from '$lib/sales/people/types';
import type { PageServerLoad } from './$types';

/** A lead the rep booked, read only. A lead they may change opens on the ordinary page. */
export const load: PageServerLoad = async ({ fetch, request, params, url }) => {
	const cookie = request.headers.get('cookie');
	const [person, timeline] = await Promise.all([
		api(fetch, `/api/sales/people/${params.id}`, { cookie }),
		api(fetch, `/api/sales/people/${params.id}/timeline?limit=100`, { cookie })
	]);
	for (const r of [person, timeline]) {
		if (r.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname)}`);
		if (r.status === 404) error(404, 'Not found');
		if (!r.ok) error(500, await errorText(r));
	}
	const detail = (await person.json()) as PersonDetail;
	if (!detail.read_only) redirect(303, `/sales/people/${params.id}`);
	return { person: detail, timeline: (await timeline.json()) as TimelinePage };
};
