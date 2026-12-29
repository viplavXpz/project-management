import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { istToday } from '$lib/format';
import { periodRange, repDashboardQuery, reportQuery, type NumbersReport } from '$lib/sales/lead/judging';
import { query, type By, type NumbersResponse } from '$lib/sales/lead/numbers';
import { seesTeamNumbers } from '$lib/sales/nav';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

const DAY = 86_400_000;

/** `days` before `day` (both `YYYY-MM-DD`). */
function before(day: string, days: number): string {
	return new Date(Date.parse(`${day}T00:00:00Z`) - days * DAY).toISOString().slice(0, 10);
}

const CUTS = ['week', 'rep', 'list', 'segment', 'country'];

type RepNumbers = components['schemas']['RepNumbers'];

/** The sales manager gets the report judging each rep (and, once a rep is chosen, that rep's
 *  dashboard), or with `view=calls` the calls cut by week, list and so on. A rep gets their own
 *  report and dashboard. */
export const load: PageServerLoad = async ({ fetch, request, url, parent }) => {
	const { me } = await parent();
	const team = seesTeamNumbers(me);
	const cookie = request.headers.get('cookie');
	const get = async (path: string) => {
		const res = await api(fetch, path, { cookie });
		if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname + url.search)}`);
		if (res.status === 404) error(404, 'Not found');
		if (res.status === 422) return null;
		if (!res.ok) error(500, 'Could not load the numbers');
		return res.json();
	};

	const today = istToday();
	const asked = url.searchParams.get('by');
	// A "Cut by" address is the calls view, as such links were before.
	const view: 'reps' | 'calls' = team && (url.searchParams.get('view') === 'calls' || asked !== null) ? 'calls' : 'reps';
	const by = (asked && CUTS.includes(asked) ? asked : 'week') as By;
	const repId = team ? (url.searchParams.get('rep_id') ?? '') : '';
	const askedMarket = url.searchParams.get('market') ?? '';
	const market = team && (askedMarket === 'india' || askedMarket === 'international') ? askedMarket : '';

	// The manager judges a month; a rep looks at their week.
	const usual = view === 'calls' ? { from: before(today, 29), to: today } : periodRange(team ? 'month' : 'week', today)!;
	const to = url.searchParams.get('to') || usual.to;
	const from = url.searchParams.get('from') || (url.searchParams.get('to') ? before(to, 29) : usual.from);

	const own = repDashboardQuery(from, to, today);
	if (repId) own.query.set('rep_id', repId);
	const day = url.searchParams.get('day');
	if (day) own.query.set('day', day);

	const reps_view = view === 'reps';
	const [rep, report, numbers] = await Promise.all([
		reps_view && (!team || repId) ? get(`/api/sales/numbers/rep?${own.query}`) : null,
		reps_view ? get(`/api/sales/numbers/report?${reportQuery({ from, to, market, repId })}`) : null,
		reps_view ? null : get(`/api/sales/numbers?${query({ from, to, by, repId, market })}`)
	]);
	// Who can be picked: the report's reps (everyone who takes leads). The calls view, or days the
	// report refused, ask a one-day report for them.
	const pickable = team
		? ((report as NumbersReport | null) ??
			((await get(`/api/sales/numbers/report?${reportQuery({ from: today, to: today })}`)) as NumbersReport | null))
		: null;
	const reps = (pickable?.reps ?? []).map((r) => ({ value: r.rep_id, label: r.name }));
	return {
		view,
		rep: rep as RepNumbers | null,
		report: report as NumbersReport | null,
		numbers: numbers as NumbersResponse | null,
		reps,
		period: own.period,
		from,
		to,
		by,
		repId,
		market
	};
};
