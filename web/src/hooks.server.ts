import type { Handle } from '@sveltejs/kit/hooks';
import { api } from '$lib/api/client';
import { parseStorageOrigins, withStorageOrigins } from '$lib/server/csp';

/** The storage origins media is served from (D22), read once at startup from the runtime
 *  environment (one production build serves every environment). Validated here, so a bad value
 *  stops the server at start instead of sending a wider or broken policy. */
const STORAGE_ORIGINS = parseStorageOrigins(process.env.STORAGE_ORIGINS);
withStorageOrigins("default-src 'self'", STORAGE_ORIGINS);
if (STORAGE_ORIGINS.length === 0 && process.env.NODE_ENV === 'production') {
	console.warn('STORAGE_ORIGINS is not set: the Content-Security-Policy will block all media');
}

/** Part of the session cookie's name in every environment: `__Host-xp_session` on https (Plan 8
 *  H6) and `xp_session` on plain-http development. Only used to skip `/api/me` for visitors
 *  without one; the API decides who is signed in. */
const SESSION_COOKIE_MARK = 'xp_session';

/** Loads the signed-in person (`GET /api/me`) into `event.locals.me`.
 *
 *  Only a 401 means "signed out". Any other failure (a 5xx while the API restarts, a network
 *  error, an unexpected status) sets `event.locals.apiUnavailable` instead, so the signed-in
 *  area shows a "try again in a moment" page rather than sending a signed-in person to sign-in.
 *
 *  Every HTML response then gets the storage origins added to its Content-Security-Policy
 *  (`media-src`, `img-src`, `connect-src` only; the dev server sends no policy). */
export const handle: Handle = async ({ event, resolve }) => {
	event.locals.me = null;
	event.locals.apiUnavailable = false;
	const cookie = event.request.headers.get('cookie');
	if (cookie?.includes(SESSION_COOKIE_MARK)) {
		try {
			const res = await api(event.fetch, '/api/me', { cookie });
			if (res.ok) event.locals.me = await res.json();
			else if (res.status !== 401) event.locals.apiUnavailable = true;
		} catch {
			event.locals.apiUnavailable = true;
		}
	}
	const response = await resolve(event);
	const csp = response.headers.get('content-security-policy');
	if (csp && response.headers.get('content-type')?.startsWith('text/html')) {
		response.headers.set('content-security-policy', withStorageOrigins(csp, STORAGE_ORIGINS));
	}
	return response;
};
