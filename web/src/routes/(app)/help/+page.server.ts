import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import type { PageServerLoad } from './$types';

/** Help: the articles and the walk-throughs. The projects a walk-through can be shown on come with it. */
export const load: PageServerLoad = async ({ fetch, request, url }) => {
	const res = await api(fetch, '/api/projects', { cookie: request.headers.get('cookie') });
	if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname + url.search)}`);
	if (!res.ok) error(500, 'Could not load projects');
	const list = (await res.json()) as { id: string; name: string }[];
	return { projects: list.map((p) => ({ id: p.id, name: p.name })) };
};
