import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import type { HistoryEntryClient, HistoryEntryStudio } from '$lib/project/types';
import type { PageServerLoad } from './$types';

/** The whole history of one project, for either audience (Plan 6 D14): the newest page here, older pages on request. */
export const load: PageServerLoad = async ({ fetch, request, params, locals }) => {
	const cookie = request.headers.get('cookie');
	const base = `/api/projects/${encodeURIComponent(params.id)}`;
	const signIn = `/sign-in?return_to=${encodeURIComponent(`/projects/${params.id}/history`)}`;

	async function get<T>(path: string): Promise<T> {
		const res = await api(fetch, `${base}${path}`, { cookie });
		if (res.status === 401) redirect(303, signIn);
		if (res.status === 404) error(404, 'Not found');
		if (!res.ok) error(500, 'Could not load the history');
		return (await res.json()) as T;
	}

	const side = locals.me?.side === 'studio' ? ('studio' as const) : ('client' as const);
	const project = await get<{ name: string }>('');
	const entries = await get<(HistoryEntryClient | HistoryEntryStudio)[]>('/history');
	return { id: params.id, side, name: project.name, entries };
};
