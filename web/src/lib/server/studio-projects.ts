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
	return { side: 'studio' as const, projects: (await res.json()) as Studio[], archived };
}
