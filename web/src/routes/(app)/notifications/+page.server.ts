import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { errorText } from '$lib/admin/errors';
import { CATEGORY_KEYS } from '$lib/notify/labels';
import type { NoticePage } from '$lib/notify/types';
import type { PageServerLoad } from './$types';

const PAGE_SIZE = 30;

/** Notifications (Plan 7 D20): the person's own notices, 30 to a page, newest first. The page
 *  is refreshed by a live hint (`app:notices`). */
export const load: PageServerLoad = async ({ fetch, request, url, depends }) => {
	depends('app:notices');
	const category = url.searchParams.get('category') ?? '';
	const before = url.searchParams.get('before') ?? '';
	const query = new URLSearchParams({ limit: String(PAGE_SIZE) });
	if ((CATEGORY_KEYS as string[]).includes(category)) query.set('category', category);
	if (before) query.set('before', before);
	const res = await api(fetch, `/api/me/notices?${query}`, { cookie: request.headers.get('cookie') });
	if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname)}`);
	if (res.status === 400) redirect(303, '/notifications');
	if (!res.ok) error(500, await errorText(res));
	return {
		page: (await res.json()) as NoticePage,
		category: (CATEGORY_KEYS as string[]).includes(category) ? category : '',
		paged: before !== '',
		width: 'read' as const
	};
};
