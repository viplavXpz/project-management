import { error } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { errorText } from '$lib/admin/errors';
import type { components } from '$lib/api/schema';
import { istToday } from '$lib/format';
import { dayFromNumber, dayNumber, weekStart } from '$lib/schedule/dates';
import { DAY_WIDTH, ZOOMS, type ProjectInfo, type ScheduleView, type ViewMode, type Zoom } from '$lib/schedule/types';
import { MAX_WINDOW_DAYS, wantedWindow } from '$lib/schedule/virtual';
import type { PageServerLoad } from './$types';

type Studio = components['schemas']['ProjectSummaryStudio'];

type Board =
	| { ok: true; schedule: ScheduleView; projectInfo: Record<string, ProjectInfo> }
	| { ok: false; message: string; signIn?: string };

/** The timeline width the first window is fetched for (the browser refetches as it scrolls). */
const ASSUMED_WIDTH_PX = 1000;

/**
 * The studio schedule (Plan 5 S1): `schedule.view_all` only (anyone else gets the same 404 as
 * the API gives). The first window is fetched here for a fast first paint; the page refetches
 * after that. Query: `view=person|project`, `zoom=week|2w|month|quarter|year`, `from`, `list=1`.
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
	const from = /^\d{4}-\d{2}-\d{2}$/.test(asked) && !Number.isNaN(dayNumber(asked)) && asked >= '2000-01-01' && asked <= '2100-12-31'
		? asked
		: weekStart(istToday());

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

	// The window and the projects' health are fetched together and streamed: the page's frame is
	// sent at once (first paint) and the window, which is large, follows it. The permission was
	// checked above, so a failure here is shown in the page, not as an error page.
	const window = `/api/schedule?from=${dayFromNumber(first)}&to=${dayFromNumber(last)}`;
	const board = Promise.all([api(fetch, window, { cookie }), api(fetch, '/api/projects', { cookie })]).then(
		async ([res, projects]): Promise<Board> => {
			if (res.status === 401) {
				return {
					ok: false,
					message: 'Your session has ended.',
					signIn: `/sign-in?return_to=${encodeURIComponent(url.pathname + url.search)}`
				};
			}
			if (!res.ok) return { ok: false, message: await errorText(res) };
			const schedule = (await res.json()) as ScheduleView;
			// Health and whose turn (D11) come from the projects list, joined here.
			const projectInfo: Record<string, ProjectInfo> = {};
			if (projects.ok) {
				for (const p of (await projects.json()) as Studio[]) projectInfo[p.id] = { health: p.health, turn: p.turn };
			}
			return { ok: true, schedule, projectInfo };
		}
	).catch((): Board => ({ ok: false, message: 'Could not load the schedule. Reload the page to try again.' }));

	return { board, view, zoom, from, list, listFrom: weekStart(from) };
};
