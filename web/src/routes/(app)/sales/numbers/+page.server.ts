import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { istToday } from '$lib/format';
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

const PERIODS = ['today', 'week', 'month', 'custom'] as const;

/** A rep gets their own dashboard. The sales manager gets the team's numbers of the days in the
 *  address (the last 30 days when none) and, once a rep is chosen, that rep's dashboard too. */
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

	const to = url.searchParams.get('to') || istToday();
	const from = url.searchParams.get('from') || before(to, 29);
	const asked = url.searchParams.get('by') ?? 'week';
	const by = (team && CUTS.includes(asked) ? asked : 'week') as By;
	const repId = team ? (url.searchParams.get('rep_id') ?? '') : '';

	const askedMarket = url.searchParams.get('market') ?? '';
	const market = team && (askedMarket === 'india' || askedMarket === 'international') ? askedMarket : '';

	const period = PERIODS.find((p) => p === url.searchParams.get('period')) ?? 'week';
	const own = new URLSearchParams();
	if (repId) own.set('rep_id', repId);
	const day = url.searchParams.get('day');
	if (day) own.set('day', day);
	const [pfrom, pto] = [url.searchParams.get('pfrom'), url.searchParams.get('pto')];
	if (period === 'custom' && pfrom && pto) {
		own.set('from', pfrom);
		own.set('to', pto);
	} else if (period !== 'custom') own.set('period', period);

	const [rep, numbers, everyone] = await Promise.all([
		!team || repId ? get(`/api/sales/numbers/rep?${own}`) : null,
		team ? get(`/api/sales/numbers?${query({ from, to, by, repId, market })}`) : null,
		// Who can be picked: by rep, everyone who takes leads is listed.
		team ? get(`/api/sales/numbers?${query({ from: istToday(), to: istToday(), by: 'rep' })}`) : null
	]);
	const reps = ((everyone as NumbersResponse | null)?.rows ?? [])
		.filter((r) => r.key)
		.map((r) => ({ value: r.key, label: r.label }));
	return { rep: rep as RepNumbers | null, numbers: numbers as NumbersResponse | null, reps, period, from, to, by, repId, market };
};
