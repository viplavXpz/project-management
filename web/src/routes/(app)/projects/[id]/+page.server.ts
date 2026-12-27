import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import type {
	ClientMilestone,
	ClientPlan,
	ClientProject,
	DateChange
} from '$lib/project/types';
import type { PlanQuestion, ReviewStateClient } from '$lib/client/types';
import { loadStudioProject } from '$lib/server/studio-project';
import { projectCaps } from '$lib/project/versions';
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
	// The project's own rights (D1, D2: a guest's are a freelancer's, the share is the Lead's).
	const caps = projectCaps(me, params.id);
	const can = [...caps];

	if (me?.side === 'studio') {
		// Its rows also show versions and comments: those hints refresh it too.
		depends('app:versions');
		depends('app:comments');
		return loadStudioProject(params.id, get, caps, !!me.preview_of);
	}

	// Plan 6 D18: the client's page reloads with `invalidate('app:client-progress')` (on window
	// focus now; Plan 7's live updates later).
	depends('app:client-progress');
	const project = (await get<ClientProject>(''))!;
	const [milestones, plan, dateChanges, review, questions, progress, others] = await Promise.all([
		get<ClientMilestone[]>('/milestones').then((x) => x ?? []),
		get<ClientPlan>('/plan').then((x) => x!),
		get<DateChange[]>('/date-changes').then((x) => x ?? []),
		// How each review was approved (in the portal, or added by the studio), and reopened ones.
		get<ReviewStateClient>('/review', true),
		project.plan_status === 'sent' ? get<PlanQuestion[]>('/plan/questions', true).then((x) => x ?? []) : [],
		// What waits on the client (the server's one rule, Plan 6 D7) and where things stand: the
		// newest five history entries come with it (D14); the full history has its own page.
		get<ClientProgress>('/progress').then((x) => x!),
		// Only someone with another project can have a list to go back to.
		Object.keys(me?.project_caps ?? {}).length > 1
			? api(fetch, '/api/projects', { cookie }).then(async (r) =>
					r.ok ? ((await r.json()) as ClientProject[]).filter((p) => p.id !== params.id).map((p) => ({ id: p.id, name: p.name })) : []
				)
			: []
	]);
	return {
		side: 'client' as const,
		id: params.id,
		project,
		others,
		milestones,
		plan,
		dateChanges,
		review,
		questions,
		progress,
		can
	};
};
