import { api } from '$lib/api/client';
import { adminGet } from '$lib/admin/load';
import { type Choices, type ChoicesAnswer, choiceOptions, countryOptions } from '$lib/sales/people/table/columns';
import type { ViewsAnswer } from '$lib/sales/people/table/views-api';
import type { StatusesResponse } from '$lib/sales/people/types';
import type { LayoutServerLoad } from './$types';

/** What Today's table draws around its rows: the statuses, the choices of the choice columns and
 *  the saved views. A layout load of its own, with no `app:sales_today` dependency, so a live hint
 *  reads only Today (the page's load). Read here, so an older API's 404 makes no browser network
 *  line. A preview and a look at a rep's day read no views, and a preview no choices (every read
 *  in a preview is audited). */
export const load: LayoutServerLoad = async ({ fetch, request, url, parent }) => {
	const { me } = await parent();
	const cookie = request.headers.get('cookie');
	const rep = url.searchParams.get('rep');
	const other = rep && rep !== me.user_id ? rep : null;
	const seeAll = (me.sales_caps ?? []).includes('sales.see_all');
	const own = !other && !me.preview_of;
	const ask = (column: string) => api(fetch, `/api/sales/people/choices?table=people&column=${column}`, { cookie });
	const quiet = <T>(p: Promise<T>) => p.catch(() => null);
	const asked = !me.preview_of;
	const [statuses, viewsRes, list, source, country, owner, booked, reps] = await Promise.all([
		quiet(adminGet<StatusesResponse>(fetch, request, '/api/sales/statuses', { optional: true })),
		own ? quiet(api(fetch, '/api/sales/views?table=today', { cookie })) : Promise.resolve(null),
		asked ? quiet(ask('list')) : Promise.resolve(null),
		asked ? quiet(ask('source')) : Promise.resolve(null),
		asked ? quiet(ask('country')) : Promise.resolve(null),
		asked && seeAll ? quiet(ask('owner')) : Promise.resolve(null),
		asked && seeAll ? quiet(ask('booked_by')) : Promise.resolve(null),
		// Whose day can be looked at ("Viewing: Me"), for who sees every lead.
		asked && seeAll ? quiet(api(fetch, '/api/sales/reps', { cookie })) : Promise.resolve(null)
	]);
	type Rep = { user_id: string; name: string; is_lead?: boolean };
	const people: Rep[] = reps && reps.ok ? ((await reps.json()) as { reps: Rep[] }).reps : [];

	const choices: Choices = {};
	const read = async (column: keyof Choices, res: Response | null) => {
		if (res && res.ok) choices[column] = choiceOptions(column, (await res.json()) as ChoicesAnswer);
	};
	await Promise.all([read('list', list), read('source', source), read('country', country), read('owner', owner), read('booked_by', booked)]);
	// An older API has no choices endpoint: fall back on what it has.
	if (asked && !choices.country) {
		const r = await quiet(api(fetch, '/api/sales/people/countries', { cookie }));
		if (r && r.ok) choices.country = countryOptions(((await r.json()) as { countries: string[] }).countries);
	}
	if (asked && seeAll && !choices.owner && people.length) choices.owner = people.map((p) => ({ value: p.user_id, label: p.name }));
	return {
		statuses: statuses?.statuses ?? [],
		lostReasons: statuses?.lost_reasons ?? [],
		choices,
		// The SDRs whose day can be looked at; the viewer's own is "Me".
		reps: people.filter((p) => !p.is_lead && p.user_id !== me.user_id).map((p) => ({ user_id: p.user_id, name: p.name })),
		// null: no saved views (a preview, a rep's day, or an older API).
		views: viewsRes && viewsRes.ok ? ((await viewsRes.json()) as ViewsAnswer) : null
	};
};
