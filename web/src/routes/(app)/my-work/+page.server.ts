import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { errorText } from '$lib/admin/errors';
import type { WorkView } from '$lib/work/types';
import type { PageServerLoad } from './$types';

/** My work (Plan 5 S4): the person's own open work, grouped by due day in IST. Studio only. */
export const load: PageServerLoad = async ({ fetch, request, locals, url, depends }) => {
	// What a live hint about the person's work, its comments or its versions refreshes. (A server
	// load's own fetches are not a dependency: without these names nothing refetches.)
	depends('app:work', 'app:comments', 'app:versions');
	if (!locals.me || locals.me.side !== 'studio') error(404, 'Not found');
	// UX 5.8: someone who only sells has no studio work: their list is Today.
	if (locals.me.studio_caps.length === 0 && locals.me.sales_caps.length > 0) redirect(307, '/sales/today');
	const res = await api(fetch, '/api/me/work', { cookie: request.headers.get('cookie') });
	if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname)}`);
	if (res.status === 404) error(404, 'Not found');
	if (!res.ok) error(500, await errorText(res));
	return { work: (await res.json()) as WorkView };
};
