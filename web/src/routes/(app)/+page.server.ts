import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { landing } from '$lib/nav';
import { loadStudioHome } from '$lib/server/studio-home';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type Client = components['schemas']['ProjectSummaryClient'];
type ClientHome = components['schemas']['ClientHome'];

/** Where each person lands: a Lead Artist or Admin on the studio home, an artist on My work, a client on
 *  their project (or the list of them when there are two or more). */
export const load: PageServerLoad = async ({ fetch, request, locals, url, depends }) => {
	const me = locals.me!;
	if (me.side === 'studio') {
		// Sales CRM: someone in the sales area with no studio role lands there.
		if (landing(me) === 'sales') redirect(307, '/sales/today');
		if (landing(me) === 'work') redirect(307, url.search ? `/projects${url.search}` : '/my-work');
		return loadStudioHome({ fetch, request, url, depends }, me);
	}

	// Plan 6 S4: the client home (D15); reloaded on window focus (D18, and Plan 7's live updates).
	depends('app:client-home');
	const cookie = request.headers.get('cookie');
	const res = await api(fetch, '/api/projects', { cookie });
	if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname + url.search)}`);
	if (!res.ok) error(500, 'Could not load projects');
	const projects = (await res.json()) as Client[];
	if (projects.length === 1) redirect(307, `/projects/${projects[0].id}`);
	const homeRes = await api(fetch, '/api/me/home', { cookie });
	if (!homeRes.ok) error(500, 'Could not load your home');
	return {
		side: 'client' as const,
		clientProjects: projects,
		home: (await homeRes.json()) as ClientHome
	};
};
