import { adminGet } from '$lib/admin/load';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type Company = components['schemas']['CompanyView'];
type Template = components['schemas']['TemplateView'];

/** Creating a project needs `project.create`; anyone else gets the plain not-found page. */
export const load: PageServerLoad = async ({ fetch, request, locals }) => {
	const [companies, templates] = await Promise.all([
		adminGet<Company[]>(fetch, request, '/api/companies'),
		adminGet<Template[]>(fetch, request, '/api/templates')
	]);
	return {
		companies: companies ?? [],
		templates: templates ?? [],
		canInvite: !!locals.me?.studio_caps.includes('client.invite'),
		width: 'read' as const
	};
};
