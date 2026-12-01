import type { HistoryEntryStudio, StudioProject } from '$lib/project/types';
import { projectCaps } from '$lib/project/versions';
import { projectGetter } from '$lib/project/versions-load';
import { error } from '@sveltejs/kit';
import { canReadCorrectionHelp } from '$lib/help/links';
import type { PageServerLoad } from './$types';

/** Pages of 200 entries; a decision history this long is exported, not read on screen. */
const MAX_PAGES = 25;

/**
 * Plan 8 H3: the studio's "Decision history" page: every history entry (Plan 3B's list, studio
 * wording) and, with `history.export`, the CSV and PDF export. Studio only: a client gets the
 * plain not-found page here (the export is never reachable from client routes; Plan 6's client
 * "See all history" page merges into this route, keeping the export studio-only).
 */
export const load: PageServerLoad = async ({ fetch, request, params, locals }) => {
	if (locals.me?.side !== 'studio') error(404, 'Not found');
	const caps = projectCaps(locals.me, params.id);
	const get = projectGetter(fetch, request, params.id, `/projects/${params.id}/history`);
	const project = (await get<StudioProject>(''))!;
	const history: HistoryEntryStudio[] = [];
	let before: string | null = null;
	for (let page = 0; page < MAX_PAGES; page++) {
		const query: string = before ? `?before=${encodeURIComponent(before)}` : '';
		const got: HistoryEntryStudio[] = (await get<HistoryEntryStudio[]>(`/history${query}`)) ?? [];
		history.push(...got);
		if (got.length < 200) break;
		before = got[got.length - 1].id;
	}
	return {
		id: params.id,
		project,
		history,
		canExport: caps.has('history.export'),
		// Gate P-1: recorded entries link "how to correct" for those who may read it.
		canCorrect: canReadCorrectionHelp(locals.me.studio_caps),
		// Preview-as is viewing only: an export writes its audit entry, so it is not offered.
		previewing: !!locals.me.preview_of
	};
};
