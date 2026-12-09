import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { errorText } from '$lib/admin/errors';
import type { CompanyDetail } from '$lib/sales/people/types';
import type { PageServerLoad } from './$types';

export const load: PageServerLoad = async ({ fetch, request, params, url, depends }) => {
	depends('app:sales_today');
	const res = await api(fetch, `/api/sales/companies/${params.id}`, { cookie: request.headers.get('cookie') });
	if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname)}`);
	if (res.status === 404) error(404, 'Not found');
	if (!res.ok) error(500, await errorText(res));
	return { company: (await res.json()) as CompanyDetail };
};
