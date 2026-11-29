import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import type {
	ClientMilestone,
	ClientPlan,
	ClientProject,
	DateChange,
	DelayFlag,
	PeopleClient,
	PeopleStudio,
	Person,
	StudioMilestone,
	StudioPlan,
	StudioProject,
	StudioProjectPerson
} from '$lib/project/types';
import type { PageServerLoad } from './$types';

/** One project: the studio's workspace, or the client's view of how it is going. */
export const load: PageServerLoad = async ({ fetch, request, params, locals }) => {
	const cookie = request.headers.get('cookie');
	const base = `/api/projects/${encodeURIComponent(params.id)}`;
	const signIn = `/sign-in?return_to=${encodeURIComponent(`/projects/${params.id}`)}`;

	async function get<T>(path: string, optional = false): Promise<T | null> {
		const res = await api(fetch, `${base}${path}`, { cookie });
		if (res.status === 401) redirect(303, signIn);
		// One answer for "does not exist" and "not yours": the plain not-found page.
		if (res.status === 404) {
			if (optional) return null;
			error(404, 'Not found');
		}
		if (!res.ok) error(500, 'Could not load the project');
		return (await res.json()) as T;
	}

	const me = locals.me;
	const caps = new Set<string>([...(me?.studio_caps ?? []), ...(me?.project_caps?.[params.id] ?? [])]);
	const can = [...caps];

	if (me?.side === 'studio') {
		const project = (await get<StudioProject>(''))!;
		const milestones = (await get<StudioMilestone[]>('/milestones')) ?? [];
		const plan = (await get<StudioPlan>('/plan'))!;
		const dateChanges = (await get<DateChange[]>('/date-changes')) ?? [];
		const flags = caps.has('delay_flag.view') ? ((await get<DelayFlag[]>('/delay-flags', true)) ?? []) : [];
		const people = caps.has('task.assign')
			? ((await get<Person[]>('/assignable-people', true)) ?? [])
			: [];
		const projectPeople = caps.has('client.invite')
			? await get<PeopleStudio>('/people', true)
			: null;
		const studioPeople =
			caps.has('task.assign') && caps.has('people.view_artist_names')
				? await get<StudioProjectPerson[]>('/studio-people', true)
				: null;
		return {
			studioPeople,
			side: 'studio' as const,
			id: params.id,
			project,
			milestones,
			plan,
			dateChanges,
			flags,
			people,
			projectPeople,
			can
		};
	}

	const project = (await get<ClientProject>(''))!;
	const milestones = (await get<ClientMilestone[]>('/milestones')) ?? [];
	const plan = (await get<ClientPlan>('/plan'))!;
	const dateChanges = (await get<DateChange[]>('/date-changes')) ?? [];
	const projectPeople = caps.has('client.invite')
		? await get<PeopleClient>('/people', true)
		: null;
	return { side: 'client' as const, id: params.id, project, milestones, plan, dateChanges, projectPeople, can };
};
