import { api } from '$lib/api/client';
import type { components } from '$lib/api/schema';
import type { ClientProgress } from '$lib/home/types';
import { clientHead, studioHead, type ClientHead, type StudioHead } from '$lib/project/head';
import type { ClientProject, ContactView, DateChange, PeopleStudio, StudioPlan, StudioProjectPerson } from '$lib/project/types';

/** Reads one path under `/api/projects/{id}`; with `optional`, a 404 is null. */
type Get = <T>(path: string, optional?: boolean) => Promise<T | null>;

/** The studio's project head for a page that is not the overview (which has all of it already). */
export async function loadStudioHead(get: Get, caps: Set<string>, previewing = false): Promise<StudioHead> {
	const [overview, plan, dateChanges, projectPeople, studioPeople, contact] = await Promise.all([
		get<components['schemas']['ProjectOverview']>('/overview').then((x) => x!),
		get<StudioPlan>('/plan').then((x) => x!),
		get<DateChange[]>('/date-changes').then((x) => x ?? []),
		// A preview is read-only: the people list is read by a changing right (client.invite), so asking only fails.
		caps.has('client.invite') && !previewing ? get<PeopleStudio>('/people', true) : null,
		caps.has('task.assign') && caps.has('people.view_artist_names') ? get<StudioProjectPerson[]>('/studio-people', true) : null,
		get<ContactView>('/contact', true)
	]);
	return studioHead({ overview, plan, dateChanges, projectPeople, studioPeople, contact });
}

/** The client's project head. `have` passes what the page has loaded already. */
export async function loadClientHead(
	get: Get,
	fetchFn: typeof fetch,
	request: Request,
	me: { project_caps?: Record<string, unknown> | null },
	id: string,
	have: { project?: ClientProject; progress?: ClientProgress } = {}
): Promise<ClientHead> {
	const cookie = request.headers.get('cookie');
	const [project, progress, others] = await Promise.all([
		have.project ?? get<ClientProject>('').then((x) => x!),
		have.progress ?? get<ClientProgress>('/progress').then((x) => x!),
		// Only someone with another project can have a list to go back to.
		Object.keys(me.project_caps ?? {}).length > 1
			? api(fetchFn, '/api/projects', { cookie }).then(async (r) =>
					r.ok ? ((await r.json()) as ClientProject[]).filter((p) => p.id !== id).map((p) => ({ id: p.id, name: p.name })) : []
				)
			: []
	]);
	return clientHead(project, progress, others);
}
