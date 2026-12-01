import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { istToday, istWeek } from '$lib/format';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type Studio = components['schemas']['ProjectSummaryStudio'];
type Client = components['schemas']['ProjectSummaryClient'];
type Counters = components['schemas']['Counters'];
type ClientHome = components['schemas']['ClientHome'];

export type Filter = 'waiting' | 'client_overdue' | 'at_risk' | 'late' | 'due_week';
const FILTERS: Filter[] = ['waiting', 'client_overdue', 'at_risk', 'late', 'due_week'];

/** The projects this person may see: the studio's projects home, or a client's project cards. */
export const load: PageServerLoad = async ({ fetch, request, locals, url, depends }) => {
	const cookie = request.headers.get('cookie');
	const archived = url.searchParams.get('archived') === '1' && locals.me?.side === 'studio';
	const res = await api(fetch, archived ? '/api/projects?include_archived=true' : '/api/projects', { cookie });
	if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname + url.search)}`);
	if (!res.ok) error(500, 'Could not load projects');
	const projects = (await res.json()) as Array<Studio | Client>;

	if (locals.me?.side !== 'studio') {
		// Plan 6 S4: the client home (D15); reloaded on window focus (D18, and Plan 7's live updates).
		depends('app:client-home');
		const homeRes = await api(fetch, '/api/me/home', { cookie });
		if (!homeRes.ok) error(500, 'Could not load your home');
		return {
			side: 'client' as const,
			clientProjects: projects as Client[],
			home: (await homeRes.json()) as ClientHome
		};
	}

	const countersRes = await api(fetch, '/api/projects/counters', { cookie });
	if (!countersRes.ok) error(500, 'Could not load projects');
	const counters = (await countersRes.json()) as Counters;

	const view = url.searchParams.get('view') === 'board' ? ('board' as const) : ('list' as const);
	const asked = url.searchParams.get('filter') as Filter | null;
	const filter = asked && FILTERS.includes(asked) ? asked : null;

	const today = istToday();
	const { monday, sunday } = istWeek(today);
	const all = projects as Studio[];
	const visible = all.filter((p) => {
		if (!filter) return true;
		// The counters count live projects only: a filter shows exactly what its counter counts,
		// so archived and delivered projects never appear under one.
		if (p.stage === 'delivered' || p.archived) return false;
		switch (filter) {
			case 'waiting':
				return p.turn === 'client';
			case 'client_overdue':
				return (p.client_overdue_days ?? 0) > 0;
			case 'at_risk':
				return p.health === 'at_risk';
			case 'late':
				return p.health === 'late';
			case 'due_week':
				return !!p.delivery_date && p.delivery_date >= monday && p.delivery_date <= sunday;
		}
	});
	return {
		side: 'studio' as const,
		projects: visible,
		total: all.length,
		counters,
		view,
		filter,
		archived,
		canCreate: locals.me.studio_caps.includes('project.create')
	};
};
