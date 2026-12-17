import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import { errorText } from '$lib/admin/errors';
import type { CompanyPeople, CompanyProject, CompanyView } from '$lib/companies/company';
import type { PageServerLoad } from './$types';

/**
 * One company, prospect or client. The company itself decides what the caller sees (`sales` is null
 * for who may not read the sales part, 404 for who may not see the company at all); the people are
 * asked for only when the sales part is there.
 */
export const load: PageServerLoad = async ({ fetch, request, params, url, depends }) => {
	depends('app:sales_today');
	const cookie = request.headers.get('cookie');
	const id = encodeURIComponent(params.id);
	const [res, projects] = await Promise.all([api(fetch, `/api/companies/${id}`, { cookie }), api(fetch, `/api/companies/${id}/projects`, { cookie })]);
	if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname)}`);
	if (res.status === 404) error(404, 'Not found');
	if (!res.ok) error(500, await errorText(res));
	const company = (await res.json()) as CompanyView;
	if (projects.status === 404) error(404, 'Not found');
	if (!projects.ok) error(500, await errorText(projects));
	let people: CompanyPeople | null = null;
	if (company.sales) {
		const p = await api(fetch, `/api/companies/${id}/people`, { cookie });
		if (p.ok) people = (await p.json()) as CompanyPeople;
		else if (p.status !== 404) error(500, await errorText(p));
	}
	return {
		company,
		projects: ((await projects.json()) as { projects: CompanyProject[] }).projects,
		people
	};
};
