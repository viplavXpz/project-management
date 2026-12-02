import type { VersionClient, VersionStudio } from '$lib/media/types';
import type { ClientMilestone, ClientProject, StudioMilestone, StudioProject } from '$lib/project/types';
import { projectGetter } from '$lib/project/versions-load';
import { projectCaps } from '$lib/project/versions';
import type { CommentsClient, CommentsStudio } from '$lib/review/types';
import type { PageServerLoad } from './$types';

/**
 * The review page of one version. A version the caller may not see (an internal one for a
 * client, another project's, a deleted one) is the plain not-found page, like anything else
 * that is not theirs. The switcher lists the same milestone's versions the caller may see
 * (clients: shared ones only). The first page of comments comes with it (`app:comments`); the
 * page then polls and writes through its comment store without reloading the player.
 */
export const load: PageServerLoad = async ({ fetch, request, params, locals, depends }) => {
	depends('app:versions');
	depends('app:comments');
	const here = `/projects/${params.id}/versions/${params.vid}`;
	const get = projectGetter(fetch, request, params.id, here);
	const caps = projectCaps(locals.me, params.id);
	const vid = encodeURIComponent(params.vid);

	if (locals.me?.side === 'studio') {
		const [project, version] = await Promise.all([
			get<StudioProject>('').then((x) => x!),
			get<VersionStudio>(`/versions/${vid}`).then((x) => x!)
		]);
		const [siblings, milestones, comments] = await Promise.all([
			get<VersionStudio[]>(`/versions?milestone=${encodeURIComponent(version.milestone_id)}`).then((x) => x ?? []),
			get<StudioMilestone[]>('/milestones').then((x) => x ?? []),
			get<CommentsStudio>(`/versions/${vid}/comments`).then((x) => x ?? null)
		]);
		const milestone = milestones.find((m) => m.id === version.milestone_id) ?? null;
		return { viewer: locals.me?.user_id ?? '', side: 'studio' as const, id: params.id, project, version, siblings, milestone, comments, can: [...caps], me: locals.me.user_id, previewing: !!locals.me.preview_of };
	}

	const [project, version] = await Promise.all([
		get<ClientProject>('').then((x) => x!),
		get<VersionClient>(`/versions/${vid}`).then((x) => x!)
	]);
	const [siblings, milestones, comments] = await Promise.all([
		get<VersionClient[]>(`/versions?milestone=${encodeURIComponent(version.milestone_id)}`).then((x) => x ?? []),
		get<ClientMilestone[]>('/milestones').then((x) => x ?? []),
		get<CommentsClient>(`/versions/${vid}/comments`).then((x) => x ?? null)
	]);
	const milestone = milestones.find((m) => m.id === version.milestone_id) ?? null;
	return { viewer: locals.me?.user_id ?? '', side: 'client' as const, id: params.id, project, version, siblings, milestone, comments, can: [...caps] };
};
