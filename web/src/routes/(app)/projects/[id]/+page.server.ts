import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import type {
	ClientMilestone,
	ClientPlan,
	ClientProject,
	ContactView,
	DateChange,
	DelayFlag,
	HistoryEntryStudio,
	PeopleStudio,
	Person,
	StudioMilestone,
	StudioPlan,
	StudioProject,
	StudioProjectPerson
} from '$lib/project/types';
import type { PlanQuestion, ReviewStateClient } from '$lib/client/types';
import type { ClientProgress } from '$lib/home/types';
import type { PageServerLoad } from './$types';

/** One project: the studio's workspace, or the client's view of how it is going. */
export const load: PageServerLoad = async ({ fetch, request, params, locals, depends }) => {
	// QA-2: its fetches go to API_BASE_URL (untracked), so live hints refresh it by this key
	// (`keysFor` in $lib/live/topics.ts).
	depends(`app:project:${params.id}`);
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

	// The project itself first: a project that does not exist (or is not theirs) is the plain
	// not-found page before anything else is asked. The rest is independent: ask at once.
	if (me?.side === 'studio') {
		const project = (await get<StudioProject>(''))!;
		const [milestones, plan, dateChanges, flags, people, projectPeople, studioPeople, history, contact] = await Promise.all([
			get<StudioMilestone[]>('/milestones').then((x) => x ?? []),
			get<StudioPlan>('/plan').then((x) => x!),
			get<DateChange[]>('/date-changes').then((x) => x ?? []),
			caps.has('delay_flag.view') ? get<DelayFlag[]>('/delay-flags', true).then((x) => x ?? []) : [],
			caps.has('task.assign') ? get<Person[]>('/assignable-people', true).then((x) => x ?? []) : [],
			caps.has('client.invite') ? get<PeopleStudio>('/people', true) : null,
			caps.has('task.assign') && caps.has('people.view_artist_names')
				? get<StudioProjectPerson[]>('/studio-people', true)
				: null,
			get<HistoryEntryStudio[]>('/history').then((x) => x ?? []),
			get<ContactView>('/contact', true)
		]);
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
			history,
			contact,
			can
		};
	}

	// Plan 6 D18: the client's page reloads with `invalidate('app:client-progress')` (on window
	// focus now; Plan 7's live updates later).
	depends('app:client-progress');
	const project = (await get<ClientProject>(''))!;
	const [milestones, plan, dateChanges, review, questions, progress] = await Promise.all([
		get<ClientMilestone[]>('/milestones').then((x) => x ?? []),
		get<ClientPlan>('/plan').then((x) => x!),
		get<DateChange[]>('/date-changes').then((x) => x ?? []),
		// How each review was approved (in the portal, or added by the studio), and reopened ones.
		get<ReviewStateClient>('/review', true),
		project.plan_status === 'sent' ? get<PlanQuestion[]>('/plan/questions', true).then((x) => x ?? []) : [],
		// What waits on the client (the server's one rule, Plan 6 D7) and where things stand: the
		// newest five history entries come with it (D14); the full history has its own page.
		get<ClientProgress>('/progress').then((x) => x!)
	]);
	return {
		side: 'client' as const,
		id: params.id,
		project,
		milestones,
		plan,
		dateChanges,
		review,
		questions,
		progress,
		can
	};
};
