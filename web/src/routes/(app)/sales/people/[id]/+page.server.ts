import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { errorText } from '$lib/admin/errors';
import type { AlsoHere, CompanyDetail, PersonDetail, TimelinePage } from '$lib/sales/people/types';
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
	const detail = (await person.json()) as PersonDetail;
	// The Company tab's "Also at this company": the other reps' people, by name only. A failure here
	// leaves the list empty; it never stops the page.
	let alsoHere: AlsoHere[] = [];
	if (detail.company_id) {
		try {
			const company = await api(fetch, `/api/sales/companies/${detail.company_id}`, { cookie });
			if (company.ok) alsoHere = ((await company.json()) as CompanyDetail).also_here ?? [];
		} catch {
			/* the tab then shows only the person's own colleagues */
		}
	}
	return {
		person: detail,
		timeline: (await timeline.json()) as TimelinePage,
		alsoHere
	};
};
