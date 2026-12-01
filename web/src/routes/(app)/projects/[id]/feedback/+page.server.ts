import type { components } from '$lib/api/schema';
import type { StudioProject } from '$lib/project/types';
import { projectCaps } from '$lib/project/versions';
import { projectGetter } from '$lib/project/versions-load';
import { error } from '@sveltejs/kit';
import type { PageServerLoad } from './$types';

type Schemas = components['schemas'];

/**
 * The studio's feedback board (Plan 4 Slice E). Studio only: a client, and a studio person who
 * may not see internal versions, get the plain not-found page, like anything else that is not
 * theirs. The people a Lead can assign to come with it when the caller may assign and see names.
 */
export const load: PageServerLoad = async ({ fetch, request, params, locals, depends }) => {
	depends('app:feedback');
	const caps = projectCaps(locals.me, params.id);
	if (locals.me?.side !== 'studio' || !caps.has('version.view_internal')) error(404, 'Not found');
	const get = projectGetter(fetch, request, params.id, `/projects/${params.id}/feedback`);
	const [project, board, people] = await Promise.all([
		get<StudioProject>('').then((x) => x!),
		get<Schemas['FeedbackBoard']>('/feedback').then((x) => x!),
		caps.has('comment.assign') && caps.has('people.view_artist_names')
			? get<Schemas['Assignable'][]>('/assignable', true).then((x) => x ?? [])
			: []
	]);
	return {
		id: params.id,
		project,
		board,
		people,
		me: locals.me.user_id,
		can: [...caps],
		// Preview-as is viewing only: the page offers no writes.
		previewing: !!locals.me.preview_of
	};
};
