import { adminGet } from '$lib/admin/load';
import { api } from '$lib/api/client';
import { listCompanies } from '$lib/companies/list';
import { requestOf, startDraft, type DraftPreview, type ProjectDraft } from '$lib/project-draft/draft';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type Template = components['schemas']['TemplateView'];

/**
 * Creating a project needs `project.create`; anyone else gets the plain not-found page.
 *
 * The screen is one draft. Today it starts from the link (the helper's Edit link brings `?name=`);
 * Phase 3 opens a draft kept on the server by its id here instead, and the rest is the same.
 */
export const load: PageServerLoad = async ({ fetch, request, locals, url }) => {
	const cookie = request.headers.get('cookie');
	const caps = locals.me?.studio_caps ?? [];
	const invite = caps.includes('client.invite');
	const draft: ProjectDraft = startDraft({ name: url.searchParams.get('name') });
	// One empty row for the client person, ready to fill (an empty row is not sent).
	if (invite && !draft.client_people?.length) draft.client_people = [{ name: '', contact: '' }];
	// Clients and, for people in sales, prospects: picking a prospect makes it a client.
	const [companies, templates, days, preview] = await Promise.all([
		listCompanies(fetch, { cookie }),
		adminGet<Template[]>(fetch, request, '/api/templates'),
		// UX 10.10: the delivery picker hatches studio holidays.
		adminGet<{ holidays: string[] }>(fetch, request, '/api/calendar/days', { optional: true }),
		// The plan as it would be made, shown at once (the usual template and settings).
		api(fetch, '/api/projects/draft/preview', {
			cookie,
			method: 'POST',
			headers: { 'content-type': 'application/json' },
			body: JSON.stringify(requestOf(draft).body)
		})
			.then((r) => (r.ok ? (r.json() as Promise<DraftPreview>) : null))
			.catch(() => null)
	]);
	return {
		companies: companies ?? [],
		templates: (templates ?? []).map((t) => ({ id: t.id, name: t.name })),
		holidays: days?.holidays ?? [],
		draft,
		preview,
		can: {
			invite,
			assign: caps.includes('task.assign'),
			editPlan: caps.includes('milestone.edit'),
			share: caps.includes('version.share')
		}
	};
};
