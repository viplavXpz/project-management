import type { Handle } from '@sveltejs/kit/hooks';
import { api } from '$lib/api/client';

/** Loads the signed-in person (`GET /api/me`) into `event.locals.me`; null when signed out. */
export const handle: Handle = async ({ event, resolve }) => {
	event.locals.me = null;
	const cookie = event.request.headers.get('cookie');
	if (cookie?.includes('xp_session')) {
		try {
			const res = await api(event.fetch, '/api/me', { cookie });
			if (res.ok) event.locals.me = await res.json();
		} catch {
			// The API is unreachable: the visitor is treated as signed out.
		}
	}
	return resolve(event);
};
