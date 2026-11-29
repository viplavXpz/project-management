import type { Handle } from '@sveltejs/kit/hooks';
import { api } from '$lib/api/client';

/** Loads the signed-in person (`GET /api/me`) into `event.locals.me`.
 *
 *  Only a 401 means "signed out". Any other failure (a 5xx while the API restarts, a network
 *  error, an unexpected status) sets `event.locals.apiUnavailable` instead, so the signed-in
 *  area shows a "try again in a moment" page rather than sending a signed-in person to sign-in. */
export const handle: Handle = async ({ event, resolve }) => {
	event.locals.me = null;
	event.locals.apiUnavailable = false;
	const cookie = event.request.headers.get('cookie');
	if (cookie?.includes('xp_session')) {
		try {
			const res = await api(event.fetch, '/api/me', { cookie });
			if (res.ok) event.locals.me = await res.json();
			else if (res.status !== 401) event.locals.apiUnavailable = true;
		} catch {
			event.locals.apiUnavailable = true;
		}
	}
	return resolve(event);
};
