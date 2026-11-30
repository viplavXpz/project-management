import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';

/**
 * GET a path under one project while rendering the versions pages on the server. A lost
 * session goes to sign-in and back to `here`; a 404 ("does not exist" and "not yours" alike) is
 * the plain not-found page, or `null` for an optional call; anything else is a 500.
 */
export function projectGetter(fetchFn: typeof fetch, request: Request, project: string, here: string) {
	const cookie = request.headers.get('cookie');
	const base = `/api/projects/${encodeURIComponent(project)}`;
	return async function get<T>(path: string, optional = false): Promise<T | null> {
		const res = await api(fetchFn, `${base}${path}`, { cookie });
		if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(here)}`);
		if (res.status === 404) {
			if (optional) return null;
			error(404, 'Not found');
		}
		if (!res.ok) error(500, 'Could not load the versions');
		return (await res.json()) as T;
	};
}
