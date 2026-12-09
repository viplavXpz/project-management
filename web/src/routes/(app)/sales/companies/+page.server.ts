import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { errorText } from '$lib/admin/errors';
import type { CompanyPage } from '$lib/sales/people/types';
import type { PageServerLoad } from './$types';

/** Companies: the rep's own (the sales lead's: everyone's), searched by the address. */
export const load: PageServerLoad = async ({ fetch, request, url, depends }) => {
	depends('app:sales_today');
	const q = (url.searchParams.get('q') ?? '').slice(0, 100);
	const params = new URLSearchParams({ limit: '50' });
	if (q) params.set('q', q);
	if (url.searchParams.get('unassigned') === 'true') params.set('unassigned', 'true');
	const res = await api(fetch, `/api/sales/companies?${params}`, { cookie: request.headers.get('cookie') });
	if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname + url.search)}`);
	if (res.status === 404) error(404, 'Not found');
	if (!res.ok) error(500, await errorText(res));
	return { q, unassigned: url.searchParams.get('unassigned') === 'true', page: (await res.json()) as CompanyPage };
};
