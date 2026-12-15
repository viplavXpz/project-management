import { adminGet } from '$lib/admin/load';
import { listCompanies } from '$lib/companies/list';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type Template = components['schemas']['TemplateView'];

/** Creating a project needs `project.create`; anyone else gets the plain not-found page. */
export const load: PageServerLoad = async ({ fetch, request, locals }) => {
	// Clients and, for people in sales, prospects: picking a prospect makes it a client.
	const [companies, templates] = await Promise.all([
		listCompanies(fetch, { cookie: request.headers.get('cookie') }),
		adminGet<Template[]>(fetch, request, '/api/templates')
	]);
	return {
		companies: companies ?? [],
		templates: templates ?? [],
		canInvite: !!locals.me?.studio_caps.includes('client.invite'),
		width: 'read' as const
	};
};
