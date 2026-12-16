import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import type { components } from '$lib/api/schema';

type S = components['schemas'];
export type StudioHomeData = Awaited<ReturnType<typeof loadStudioHome>>;

/** The studio home: the server's one list of things, and the archived projects when asked for. */
export async function loadStudioHome(
	event: { fetch: typeof fetch; request: Request; url: URL; depends: (...deps: `${string}:${string}`[]) => void },
	me: S['MeResponse']
) {
	// Every hint that can add, change or finish a row (`keysFor` in $lib/live/topics.ts).
	event.depends('app:home', 'app:comments', 'app:versions', 'app:notices');
	const cookie = event.request.headers.get('cookie');
	const showArchived = event.url.searchParams.get('archived') === '1';
	const get = async <T>(path: string): Promise<T> => {
		const res = await api(event.fetch, path, { cookie });
		if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(event.url.pathname + event.url.search)}`);
		if (!res.ok) error(500, 'Could not load your home');
		return (await res.json()) as T;
	};
	const [home, projects] = await Promise.all([
		get<S['StudioHomeView']>('/api/home/studio'),
		showArchived ? get<S['ProjectSummaryStudio'][]>('/api/projects?include_archived=true') : []
	]);
	return {
		side: 'studio' as const,
		home,
		showArchived,
		archived: projects.filter((p) => p.archived),
		canCreate: me.studio_caps.includes('project.create') && !me.preview_of,
		previewing: !!me.preview_of,
		/** UX 10.5: the person's role reaches every project of the studio (its scope, from the server),
		 *  not only the ones they are on. Every artist holds `project.view`, so that cap does not say it. */
		seesAll: home.sees_all
	};
}
