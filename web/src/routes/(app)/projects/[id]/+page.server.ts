import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type Studio = components['schemas']['ProjectSummaryStudio'];
type Client = components['schemas']['ProjectSummaryClient'];

export const load: PageServerLoad = async ({ fetch, request, params }) => {
	const res = await api(fetch, `/api/projects/${encodeURIComponent(params.id)}`, {
		cookie: request.headers.get('cookie')
	});
	if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(`/projects/${params.id}`)}`);
	// One answer for "does not exist" and "not yours": the plain not-found page.
	if (res.status === 404) error(404, 'Not found');
	if (!res.ok) error(500, 'Could not load the project');
	return { project: (await res.json()) as Client & Partial<Studio> };
};
