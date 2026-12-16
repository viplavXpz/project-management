import { adminGet } from '$lib/admin/load';
import { listCompanies } from '$lib/companies/list';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type Template = components['schemas']['TemplateView'];

/** Creating a project needs `project.create`; anyone else gets the plain not-found page. */
export const load: PageServerLoad = async ({ fetch, request, locals }) => {
	// Clients and, for people in sales, prospects: picking a prospect makes it a client.
	const [companies, templates, days] = await Promise.all([
		listCompanies(fetch, { cookie: request.headers.get('cookie') }),
		adminGet<Template[]>(fetch, request, '/api/templates'),
		// UX 10.10: the delivery picker hatches studio holidays.
		adminGet<{ holidays: string[] }>(fetch, request, '/api/calendar/days', { optional: true })
	]);
	return {
		companies: companies ?? [],
		templates: templates ?? [],
		holidays: days?.holidays ?? [],
		canInvite: !!locals.me?.studio_caps.includes('client.invite'),
		width: 'read' as const
	};
};
