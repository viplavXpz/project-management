import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';

/**
 * GET an admin API path while rendering on the server. A lost session goes to sign-in; a 404
 * is the plain not-found page (or `null` for an optional call); anything else is a 500.
 */
export async function adminGet<T>(
	fetchFn: typeof fetch,
	request: Request,
	path: string,
	options: { optional?: boolean } = {}
): Promise<T | null> {
	const res = await api(fetchFn, path, { cookie: request.headers.get('cookie') });
	if (res.status === 401) {
		// Back to this screen after signing in again.
		const here = new URL(request.url);
		redirect(303, `/sign-in?return_to=${encodeURIComponent(here.pathname + here.search)}`);
	}
	if (res.status === 404) {
		if (options.optional) return null;
		error(404, 'Not found');
	}
	if (!res.ok) error(500, 'Could not load this page');
	return (await res.json()) as T;
}
