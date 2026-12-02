import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import type { PageServerLoad } from './$types';

const LISTS: Record<string, string> = { home: '/', 'my-work': '/my-work' };

/** `/n/{id}`: where a notice leads (Plan 7 D20). Emails and WhatsApp buttons use the same
 *  link. It never signs anyone in: a signed-out visitor goes through sign-in and comes back
 *  here. The API answers with the target only when the person may open it (else the same 404
 *  as for an id that does not exist) and marks the notice read when it is theirs. */
export const load: PageServerLoad = async ({ fetch, request, params, url }) => {
	// A WhatsApp message about several things opens the page that lists them all (NOTIFY-8): its
	// button can only add the last part of this path. Those pages ask for the sign-in themselves.
	const list = Object.hasOwn(LISTS, params.id) ? LISTS[params.id] : null;
	if (list) redirect(303, list);
	const res = await api(fetch, `/api/notify/link/${encodeURIComponent(params.id)}`, {
		cookie: request.headers.get('cookie')
	});
	if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname)}`);
	if (res.status === 404) error(404, 'Not found');
	if (!res.ok) error(503, 'This link could not be opened right now. Try again in a moment.');
	const { href } = (await res.json()) as { href: string };
	// Only app paths: never another site ("//host" and "/\host" are both another site, S-7).
	if (!href.startsWith('/') || href.startsWith('//') || href.includes('\\')) error(404, 'Not found');
	redirect(303, href);
};
