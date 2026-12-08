import { error, redirect } from '@sveltejs/kit';
import { errorText } from '$lib/admin/errors';
import { api } from '$lib/api/client';
import { listQuery } from '$lib/sales/whatsapp/inbox';
import type { InboxChannel, InboxFilter, InboxPage } from '$lib/sales/whatsapp/types';
import type { PageServerLoad } from './$types';

const FILTERS: InboxFilter[] = ['usual', 'mine', 'unassigned', 'all'];
const CHANNELS: InboxChannel[] = ['whatsapp', 'email', 'call'];

/** The Inbox (design §8.6): the first page of rows for the chosen view. A live hint about the
 *  Inbox (`sales_inbox`) refetches it; nothing polls. */
export const load: PageServerLoad = async ({ fetch, request, url, depends, parent }) => {
	depends('app:sales_inbox');
	const { me } = await parent();
	const rawFilter = url.searchParams.get('filter') ?? 'usual';
	const filter = (FILTERS as string[]).includes(rawFilter) ? (rawFilter as InboxFilter) : 'usual';
	const rawChannel = url.searchParams.get('channel');
	const channel = (CHANNELS as string[]).includes(rawChannel ?? '') ? (rawChannel as InboxChannel) : null;
	const res = await api(fetch, `/api/sales/inbox${listQuery(filter, channel)}`, { cookie: request.headers.get('cookie') });
	if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname)}`);
	if (res.status === 404) error(404, 'Not found');
	if (!res.ok) error(500, await errorText(res));
	const caps: string[] = (me as { sales_caps?: string[] }).sales_caps ?? [];
	return {
		page: (await res.json()) as InboxPage,
		filter,
		channel,
		person: url.searchParams.get('person'),
		canSeeAll: caps.includes('sales.see_all')
	};
};
