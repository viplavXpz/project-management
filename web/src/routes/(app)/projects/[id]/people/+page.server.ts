import { redirect } from '@sveltejs/kit';
import type { ClientProgress } from '$lib/home/types';
import type { ClientProject, PeopleClient } from '$lib/project/types';
import { projectCaps } from '$lib/project/versions';
import { projectGetter } from '$lib/project/versions-load';
import { loadClientHead } from '$lib/server/project-head';
import type { PageServerLoad } from './$types';

/** The client's people on one project, for those who may invite (the API answers 404 to the
 *  rest). The studio's people are in the side panel of its project page: this address (the
 *  "People" tab) opens that panel. */
export const load: PageServerLoad = async ({ fetch, request, params, locals }) => {
	const me = locals.me!;
	const get = projectGetter(fetch, request, params.id, `/projects/${params.id}/people`);
	if (me.side === 'studio') redirect(307, `/projects/${params.id}?open=people`);
	if (!projectCaps(me, params.id).has('client.invite')) redirect(307, `/projects/${params.id}`);
	const project = (await get<ClientProject>(''))!;
	const [people, progress] = await Promise.all([get<PeopleClient>('/people'), get<ClientProgress>('/progress')]);
	return {
		id: params.id,
		head: await loadClientHead(get, fetch, request, me, params.id, { project, progress: progress! }),
		name: project.name,
		userId: me.user_id as string,
		people: people!,
		contact: progress!.contact ?? null,
		archived: project.archived,
		previewing: !!me.preview_of
	};
};
