import type { components } from '$lib/api/schema';
import type { VersionStudio } from '$lib/media/types';
import { latestShared, projectCaps } from '$lib/project/versions';
import { projectGetter } from '$lib/project/versions-load';
import { error, redirect } from '@sveltejs/kit';
import type { PageServerLoad } from './$types';

/**
 * The old address of the feedback board. Its list is in the review room now (`?all=1`): this opens
 * the version the newest sent comment is on, else the latest the client has, else the list of versions.
 * Studio only, as before: a client, and a studio person who may not see internal versions, get the
 * plain not-found page, like anything else that is not theirs.
 */
export const load: PageServerLoad = async ({ fetch, request, params, locals }) => {
	const caps = projectCaps(locals.me, params.id);
	if (locals.me?.side !== 'studio' || !caps.has('version.view_internal')) error(404, 'Not found');
	const get = projectGetter(fetch, request, params.id, `/projects/${params.id}/feedback`);
	const [board, versions] = await Promise.all([
		get<components['schemas']['FeedbackBoard']>('/feedback').then((x) => x!),
		get<VersionStudio[]>('/versions').then((x) => x ?? [])
	]);
	const newest = board.comments.reduce<(typeof board.comments)[number] | null>(
		(a, c) => (c.sent_at && (!a?.sent_at || c.sent_at > a.sent_at) ? c : a),
		null
	);
	const vid = newest?.version_id ?? latestShared(versions)?.id;
	const base = `/projects/${encodeURIComponent(params.id)}/versions`;
	redirect(303, vid ? `${base}/${encodeURIComponent(vid)}?all=1` : base);
};
