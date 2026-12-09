import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { istToday } from '$lib/format';
import { query, type By, type NumbersResponse } from '$lib/sales/lead/numbers';
import { seesTeamNumbers } from '$lib/sales/nav';
import type { PageServerLoad } from './$types';

const DAY = 86_400_000;

/** `days` before `day` (both `YYYY-MM-DD`). */
function before(day: string, days: number): string {
	return new Date(Date.parse(`${day}T00:00:00Z`) - days * DAY).toISOString().slice(0, 10);
}

const CUTS = ['week', 'rep', 'list', 'segment', 'country'];

/** The numbers of the days in the address (the last 30 days when none). A rep gets their own,
 *  by week (what the API answers them whatever they ask). */
export const load: PageServerLoad = async ({ fetch, request, url, parent }) => {
	const { me } = await parent();
	const team = seesTeamNumbers(me);
	const to = url.searchParams.get('to') || istToday();
	const from = url.searchParams.get('from') || before(to, 29);
	const asked = url.searchParams.get('by') ?? 'week';
	const by = (team && CUTS.includes(asked) ? asked : 'week') as By;
	const repId = team ? (url.searchParams.get('rep_id') ?? '') : '';
	const res = await api(fetch, `/api/sales/numbers?${query({ from, to, by, repId })}`, {
		cookie: request.headers.get('cookie')
	});
	if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname + url.search)}`);
	if (res.status === 404) error(404, 'Not found');
	if (res.status === 422) return { numbers: null, from, to, by, repId };
	if (!res.ok) error(500, 'Could not load the numbers');
	return { numbers: (await res.json()) as NumbersResponse, from, to, by, repId };
};
