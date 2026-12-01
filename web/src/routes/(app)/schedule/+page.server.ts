import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { errorText } from '$lib/admin/errors';
import type { components } from '$lib/api/schema';
import { istToday } from '$lib/format';
import { dayFromNumber, dayNumber, weekStart } from '$lib/schedule/dates';
import { DAY_WIDTH, ZOOMS, type ProjectInfo, type ScheduleView, type ViewMode, type Zoom } from '$lib/schedule/types';
import { MAX_WINDOW_DAYS, wantedWindow } from '$lib/schedule/virtual';
import type { PageServerLoad } from './$types';

type Studio = components['schemas']['ProjectSummaryStudio'];

/** The timeline width the first window is fetched for (the browser refetches as it scrolls). */
const ASSUMED_WIDTH_PX = 1000;

/** The first window for a view starting on `from`: the timeline's and the list's four weeks. */
function firstWindow(from: string, zoom: Zoom): { first: number; last: number } {
	// The timeline's first window, joined with the list's four weeks (both are drawn; CSS shows
	// the one that fits the screen), within the API's 400 days.
	const fromN = dayNumber(from);
	const visible = Math.ceil(ASSUMED_WIDTH_PX / DAY_WIDTH[zoom]);
	const want = wantedWindow(fromN, fromN + visible - 1);
	const listFrom = dayNumber(weekStart(from));
	let first = Math.min(want.from, listFrom);
	let last = Math.max(want.to, listFrom + 27);
	if (last - first + 1 > MAX_WINDOW_DAYS) {
		first = Math.min(fromN, listFrom);
		last = first + MAX_WINDOW_DAYS - 1;
	}
	return { first, last };
}

/**
 * The studio schedule (Plan 5 S1): `schedule.view_all` only (anyone else gets the same 404 as
 * the API gives). The first window is fetched here for a fast first paint; the page refetches
 * after that. Query: `view=person|project`, `zoom=week|2w|month|quarter|year`, `from`, `list=1`.
 * Without a `from`, the view starts on the week of the API's `today` (the studio's IST day,
 * gate C-8): the web server's clock is only a first guess, corrected when the API disagrees.
 */
export const load: PageServerLoad = async ({ fetch, request, locals, url }) => {
	if (!locals.me || locals.me.side !== 'studio' || !locals.me.studio_caps.includes('schedule.view_all')) {
		error(404, 'Not found');
	}
	const cookie = request.headers.get('cookie');
	const q = url.searchParams;
	const zoom: Zoom = (ZOOMS as readonly string[]).includes(q.get('zoom') ?? '') ? (q.get('zoom') as Zoom) : '2w';
	const view: ViewMode = q.get('view') === 'project' ? 'project' : 'person';
	const list = q.get('list') === '1';
	const asked = q.get('from') ?? '';
	const given =
		/^\d{4}-\d{2}-\d{2}$/.test(asked) && !Number.isNaN(dayNumber(asked)) && asked >= '2000-01-01' && asked <= '2100-12-31';
	let from = given ? asked : weekStart(istToday());

	const fetchWindow = async (start: string): Promise<ScheduleView> => {
		const { first, last } = firstWindow(start, zoom);
		const res = await api(fetch, `/api/schedule?from=${dayFromNumber(first)}&to=${dayFromNumber(last)}`, { cookie });
		if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname + url.search)}`);
		if (res.status === 404) error(404, 'Not found');
		if (!res.ok) error(res.status === 422 ? 422 : 500, await errorText(res));
		return (await res.json()) as ScheduleView;
	};
	let schedule = await fetchWindow(from);
	// The default first day follows the API's today, not this server's clock.
	if (!given && weekStart(schedule.today) !== from) {
		from = weekStart(schedule.today);
		schedule = await fetchWindow(from);
	}

	// Health and whose turn (D11) come from the projects list, joined here.
	const projectInfo: Record<string, ProjectInfo> = {};
	const projects = await api(fetch, '/api/projects', { cookie });
	if (projects.ok) {
		for (const p of (await projects.json()) as Studio[]) projectInfo[p.id] = { health: p.health, turn: p.turn };
	}

	return { schedule, projectInfo, view, zoom, from, list, listFrom: weekStart(from) };
};
