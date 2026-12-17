import { redirect } from '@sveltejs/kit';
import type { ClientProgress } from '$lib/home/types';
import type { ClientProject, PeopleClient } from '$lib/project/types';
import { projectCaps } from '$lib/project/versions';
import { projectGetter } from '$lib/project/versions-load';
import { loadClientHead, loadStudioHead } from '$lib/server/project-head';
import type { PageServerLoad } from './$types';

/** Who is on one project: the studio's page (studio people, the client's people and contact, and the
 *  invitation behind a button), and the client's people (read-only unless the person may invite). */
export const load: PageServerLoad = async ({ fetch, request, params, locals }) => {
	const me = locals.me!;
	const get = projectGetter(fetch, request, params.id, `/projects/${params.id}/people`);
	if (me.side === 'studio') {
		const caps = projectCaps(me, params.id);
		const project = (await get<ClientProject>(''))!;
		const head = await loadStudioHead(get, caps, !!me.preview_of);
		// Nobody is shown a page of people they may not see: back to the overview.
		if (!head.projectPeople && !head.studioPeople && !head.contact && !head.lead) redirect(307, `/projects/${params.id}`);
		return {
			side: 'studio' as const,
			id: params.id,
			head,
			name: project.name,
			previewing: !!me.preview_of
		};
	}
	// Every client person reads the list (UX review 11.8); the add form needs client.invite (the roles come only then).
	const project = (await get<ClientProject>(''))!;
	const [people, progress] = await Promise.all([get<PeopleClient>('/people'), get<ClientProgress>('/progress')]);
	return {
		side: 'client' as const,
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
