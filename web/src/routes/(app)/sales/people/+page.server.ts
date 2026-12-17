import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { errorText } from '$lib/admin/errors';
import { type Choices, type ChoicesAnswer, choiceOptions, countryOptions } from '$lib/sales/people/table/columns';
import { loadViews } from '$lib/sales/people/table/views-api';
import { apolloSetUp } from '$lib/sales/imports/apollo-setup';
import type { StatusesResponse } from '$lib/sales/people/types';
import type { PageServerLoad } from './$types';

/**
 * People: a table that reads its own rows, a page at a time, in the browser. The load checks the
 * caller may be here (sign-in, Not found) and reads what the page draws before its first row: the
 * statuses, the saved views, and the choices of the choice columns (owner, booked by, list, source,
 * country). A server without the new endpoints (the previous API) answers `views: null`, and the
 * choices come from the endpoints it has (countries, reps).
 */
export const load: PageServerLoad = async ({ fetch, request, url, parent }) => {
	const cookie = request.headers.get('cookie');
	const { me } = await parent();
	const seeAll = (me?.sales_caps ?? []).includes('sales.see_all');
	const ask = (column: string) => api(fetch, `/api/sales/people/choices?table=people&column=${column}`, { cookie });
	const viewsOf = loadViews(fetch, cookie).catch((e: Error) => e);
	const [statuses, viewsRaw, list, source, country, owner, booked] = await Promise.all([
		api(fetch, '/api/sales/statuses', { cookie }),
		viewsOf,
		ask('list'),
		ask('source'),
		ask('country'),
		seeAll ? ask('owner') : Promise.resolve(null),
		seeAll ? ask('booked_by') : Promise.resolve(null)
	]);
	if (statuses.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname + url.search)}`);
	if (statuses.status === 404) error(404, 'Not found');
	if (!statuses.ok) error(500, await errorText(statuses));

	if (viewsRaw instanceof Error) error(500, viewsRaw.message);
	const views = viewsRaw;
	const choices: Choices = {};
	const read = async (column: keyof Choices, res: Response | null) => {
		if (res && res.ok) choices[column] = choiceOptions(column, (await res.json()) as ChoicesAnswer);
	};
	await Promise.all([read('list', list), read('source', source), read('country', country), read('owner', owner), read('booked_by', booked)]);

	// The previous API has no choices endpoint: fall back on what it does have.
	if (!choices.country) {
		const r = await api(fetch, '/api/sales/people/countries', { cookie });
		if (r.ok) choices.country = countryOptions(((await r.json()) as { countries: string[] }).countries);
	}
	if (seeAll && !choices.owner) {
		const r = await api(fetch, '/api/sales/reps', { cookie });
		if (r.ok) choices.owner = ((await r.json()) as { reps: { user_id: string; name: string }[] }).reps.map((p) => ({ value: p.user_id, label: p.name }));
	}
	const defs = (await statuses.json()) as StatusesResponse;
	// Whether "Find numbers and emails" can work (only asked of those who may import).
	const apollo = (me?.sales_caps ?? []).includes('sales.import') ? await apolloSetUp(fetch, cookie) : null;
	return {
		apolloSetUp: apollo,
		// Asks the layout for the table width (1,600 px).
		width: 'table' as const,
		views,
		choices,
		statuses: defs.statuses,
		lostReasons: defs.lost_reasons ?? []
	};
};
