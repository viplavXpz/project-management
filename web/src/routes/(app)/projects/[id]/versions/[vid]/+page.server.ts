import type { components } from '$lib/api/schema';
import type { VersionClient, VersionStudio } from '$lib/media/types';
import type { ClientMilestone, ClientProject, StudioMilestone, StudioProject } from '$lib/project/types';
import { projectGetter } from '$lib/project/versions-load';
import { clientReviewVersions, clientTitle, projectCaps, shortDay } from '$lib/project/versions';
import type { CommentsClient, CommentsStudio } from '$lib/review/types';
import type { PageServerLoad } from './$types';

type Schemas = components['schemas'];

/**
 * The review room of one version. A version the caller may not see (an internal one for a
 * client, another project's, a deleted one) is the plain not-found page, like anything else
 * that is not theirs. The head's version menu lists the same milestone's versions the caller may see
 * (clients: shared ones only). The first page of comments comes with it (`app:comments`); the
 * page then polls and writes through its comment store without reloading the player.
 * `?all=1` (studio, `version.view_internal`) brings the whole project's comments: the old feedback board.
 */
export const load: PageServerLoad = async ({ fetch, request, params, locals, depends, url }) => {
	depends('app:versions');
	depends('app:comments');
	const here = `/projects/${params.id}/versions/${params.vid}`;
	const get = projectGetter(fetch, request, params.id, here);
	const caps = projectCaps(locals.me, params.id);
	const vid = encodeURIComponent(params.vid);
	const base = `/projects/${params.id}/versions`;

	if (locals.me?.side === 'studio') {
		const all = url.searchParams.get('all') === '1' && caps.has('version.view_internal');
		const [project, version] = await Promise.all([
			get<StudioProject>('').then((x) => x!),
			get<VersionStudio>(`/versions/${vid}`).then((x) => x!)
		]);
		const [siblings, milestones, comments, board, people] = await Promise.all([
			get<VersionStudio[]>(`/versions?milestone=${encodeURIComponent(version.milestone_id)}`).then((x) => x ?? []),
			get<StudioMilestone[]>('/milestones').then((x) => x ?? []),
			get<CommentsStudio>(`/versions/${vid}/comments`).then((x) => x ?? null),
			all ? get<Schemas['FeedbackBoard']>('/feedback', true) : null,
			caps.has('comment.assign') && caps.has('people.view_artist_names')
				? get<Schemas['Assignable'][]>('/assignable', true).then((x) => x ?? [])
				: []
		]);
		const milestone = milestones.find((m) => m.id === version.milestone_id) ?? null;
		const name = (v: VersionStudio) => (v.client_number ? `Version ${v.client_number}` : `Draft ${v.number}`);
		return {
			viewer: locals.me?.user_id ?? '',
			side: 'studio' as const,
			id: params.id,
			project,
			version,
			siblings,
			milestone,
			comments,
			board,
			people,
			can: [...caps],
			me: locals.me.user_id,
			previewing: !!locals.me.preview_of,
			topBar: {
				title: milestone?.name ?? project.name,
				back: { label: project.name, href: `/projects/${params.id}` },
				version: {
					label: name(version),
					others: siblings
						.filter((v) => v.id !== version.id)
						.sort((a, b) => b.number - a.number)
						.map((v) => ({ label: name(v), href: `${base}/${v.id}`, note: v.visibility === 'shared' ? 'with the client' : '' }))
				}
			}
		};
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
	return {
		viewer: locals.me?.user_id ?? '',
		side: 'client' as const,
		id: params.id,
		project,
		version,
		siblings,
		milestone,
		comments,
		can: [...caps],
		topBar: {
			title: version.milestone_name,
			back: { label: project.name, href: `/projects/${params.id}` },
			version: {
				label: clientTitle(version),
				others: clientReviewVersions(siblings)
					.filter((v) => v.id !== version.id)
					.sort((a, b) => b.client_number - a.client_number)
					.map((v) => ({ label: clientTitle(v), href: `${base}/${v.id}`, note: v.shared_at ? shortDay(v.shared_at) : '' }))
			}
		}
	};
};
