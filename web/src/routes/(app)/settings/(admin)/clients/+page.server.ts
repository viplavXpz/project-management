import { api } from '$lib/api/client';
import { adminGet } from '$lib/admin/load';
import { listCompanies } from '$lib/companies/list';
import type { components } from '$lib/api/schema';
import { error } from '@sveltejs/kit';
import type { PageServerLoad } from './$types';

type Project = components['schemas']['ProjectSummaryStudio'];

/** The clients (companies that have a project), and how many projects each one has. A client's page
 *  at `/companies/{id}` holds its projects and its people. */
export const load: PageServerLoad = async ({ fetch, request }) => {
	// The same check as before: a person who may not manage clients gets the plain not-found page.
	await adminGet(fetch, request, '/api/companies?limit=1&stage=client');
	const cookie = request.headers.get('cookie');
	const companies = await listCompanies(fetch, { stage: 'client', cookie });
	if (companies === null) error(500, 'Could not load this page');
	const res = await api(fetch, '/api/projects?include_archived=true', { cookie });
	const projects = res.ok ? ((await res.json()) as Project[]) : [];
	return {
		width: 'list' as const,
		companies: companies.map((c) => ({
			...c,
			projects: projects.filter((p) => p.client_company_id === c.id).map((p) => ({ id: p.id, name: p.name, archived: p.archived }))
		}))
	};
};
