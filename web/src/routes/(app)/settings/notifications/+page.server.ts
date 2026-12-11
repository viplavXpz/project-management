import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { errorText } from '$lib/admin/errors';
import type { NotifySettings } from '$lib/notify/types';
import type { PageServerLoad } from './$types';

/** Notification settings (Plan 7 D5, D6, D9): what reaches the person, by which channel, and
 *  in which time zone. */
export const load: PageServerLoad = async ({ fetch, request, url, depends }) => {
	depends('app:notify-settings');
	const res = await api(fetch, '/api/me/notify', { cookie: request.headers.get('cookie') });
	if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname)}`);
	if (!res.ok) error(500, await errorText(res));
	return { settings: (await res.json()) as NotifySettings, width: 'read' as const };
};
