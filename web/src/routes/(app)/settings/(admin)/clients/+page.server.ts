import { api } from '$lib/api/client';
import { adminGet } from '$lib/admin/load';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type Company = components['schemas']['CompanyView'];
type Project = components['schemas']['ProjectSummaryStudio'];

/** Companies, and the projects each one has (by the company name the projects carry). */
export const load: PageServerLoad = async ({ fetch, request }) => {
	const companies = (await adminGet<Company[]>(fetch, request, '/api/companies')) ?? [];
	const res = await api(fetch, '/api/projects?include_archived=true', { cookie: request.headers.get('cookie') });
	const projects = res.ok ? ((await res.json()) as Project[]) : [];
	return {
		width: 'list' as const,
		companies: companies.map((c) => ({
			...c,
			projects: projects
				.filter((p) => p.client_company_name === c.name)
				.map((p) => ({ id: p.id, name: p.name, archived: p.archived, delivery_date: p.delivery_date ?? null }))
		}))
	};
};
