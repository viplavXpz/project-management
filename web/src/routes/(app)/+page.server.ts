import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type Studio = components['schemas']['ProjectSummaryStudio'];
type Client = components['schemas']['ProjectSummaryClient'];

/** Placeholder home: the projects this person may see (real homes come in later plans). */
export const load: PageServerLoad = async ({ fetch, request }) => {
	const res = await api(fetch, '/api/projects', { cookie: request.headers.get('cookie') });
	if (res.status === 401) redirect(303, '/sign-in');
	if (!res.ok) error(500, 'Could not load projects');
	const projects = (await res.json()) as Studio[] | Client[];
	return { projects: projects as Array<Client & Partial<Studio>> };
};
