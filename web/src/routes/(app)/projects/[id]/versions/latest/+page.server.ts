import { redirect } from '@sveltejs/kit';
import type { Version } from '$lib/media/types';
import { latestShared } from '$lib/project/versions';
import { projectGetter } from '$lib/project/versions-load';
import type { PageServerLoad } from './$types';

/** "Latest version": the newest version shown to the client, or the versions list when none is. */
export const load: PageServerLoad = async ({ fetch, request, params }) => {
	const get = projectGetter(fetch, request, params.id, `/projects/${params.id}/versions/latest`);
	const versions = (await get<Version[]>('/versions', true)) ?? [];
	const latest = latestShared(versions);
	const base = `/projects/${encodeURIComponent(params.id)}/versions`;
	redirect(303, latest ? `${base}/${encodeURIComponent(latest.id)}` : base);
};
