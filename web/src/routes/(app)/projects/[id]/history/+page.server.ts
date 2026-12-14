import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import type { HistoryEntryClient, HistoryEntryStudio } from '$lib/project/types';
import { projectCaps } from '$lib/project/versions';
import { canReadCorrectionHelp } from '$lib/help/links';
import { projectGetter } from '$lib/project/versions-load';
import { loadClientHead, loadStudioHead } from '$lib/server/project-head';
import type { PageServerLoad } from './$types';

/** The whole history of one project, for either audience (Plan 6 D14): the newest page here, older pages on request. */
export const load: PageServerLoad = async ({ fetch, request, params, locals, depends }) => {
	// Live hints refresh it by this key (`keysFor` in $lib/live/topics.ts; ruling 3).
	depends(`app:history:${params.id}`);
	const cookie = request.headers.get('cookie');
	const base = `/api/projects/${encodeURIComponent(params.id)}`;
	const signIn = `/sign-in?return_to=${encodeURIComponent(`/projects/${params.id}/history`)}`;

	async function get<T>(path: string): Promise<T> {
		const res = await api(fetch, `${base}${path}`, { cookie });
		if (res.status === 401) redirect(303, signIn);
		if (res.status === 404) error(404, 'Not found');
		if (!res.ok) error(500, 'Could not load the history');
		return (await res.json()) as T;
	}

	const side = locals.me?.side === 'studio' ? ('studio' as const) : ('client' as const);
	const project = await get<{ name: string }>('');
	const studio = locals.me?.side === 'studio';
	const headGet = projectGetter(fetch, request, params.id, `/projects/${params.id}/history`);
	const [entries, studioHead, clientHead] = await Promise.all([
		get<(HistoryEntryClient | HistoryEntryStudio)[]>('/history'),
		studio ? loadStudioHead(headGet, projectCaps(locals.me, params.id), !!locals.me?.preview_of) : null,
		studio ? null : loadClientHead(headGet, fetch, request, locals.me ?? {}, params.id)
	]);
	return {
		id: params.id,
		side,
		studioHead,
		clientHead,
		name: project.name,
		entries,
		// Plan 8 H3 (ruling H3-R1): the export is studio-only, never offered while previewing as
		// someone else (an export writes its audit entry).
		canExport: studio && !!locals.me && projectCaps(locals.me, params.id).has('history.export'),
		previewing: !!locals.me?.preview_of,
		// Gate P-1: recorded entries link "how to correct" for those who may read it.
		canCorrect: studio && canReadCorrectionHelp(locals.me?.studio_caps)
	};
};
