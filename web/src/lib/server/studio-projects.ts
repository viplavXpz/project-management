import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import type { components } from '$lib/api/schema';

type Studio = components['schemas']['ProjectSummaryStudio'];
export type StudioProjects = Awaited<ReturnType<typeof loadStudioProjects>>;

/** The projects a studio person can open, with the archived ones when asked for. */
export async function loadStudioProjects(event: { fetch: typeof fetch; request: Request; url: URL }) {
	const { fetch, url } = event;
	const archived = url.searchParams.get('archived') === '1';
	const res = await api(fetch, archived ? '/api/projects?include_archived=true' : '/api/projects', {
		cookie: event.request.headers.get('cookie')
	});
	if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname + url.search)}`);
	if (!res.ok) error(500, 'Could not load projects');
	// "Next" comes from the home's running list, where there is one for this person; without it
	// the column is left empty (the list itself never depends on it).
	const next: Record<string, { name: string; due_on: string }> = {};
	let today: string | undefined;
	const homeRes = await api(fetch, '/api/home/studio', { cookie: event.request.headers.get('cookie') }).catch(() => null);
	if (homeRes?.ok) {
		const home = (await homeRes.json()) as components['schemas']['StudioHomeView'];
		today = home.today;
		for (const r of home.running) if (r.next) next[r.project_id] = { name: r.next.milestone_name, due_on: r.next.due_on };
	}
	return { side: 'studio' as const, projects: (await res.json()) as Studio[], archived, next, today };
}
