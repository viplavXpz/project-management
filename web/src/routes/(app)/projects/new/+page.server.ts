import { redirect } from '@sveltejs/kit';
import { adminGet } from '$lib/admin/load';
import { api } from '$lib/api/client';
import { listCompanies } from '$lib/companies/list';
import { requestOf, startDraft, type DraftPreview, type ProjectDraft } from '$lib/project-draft/draft';
import { fillOf, type HelperDraft, type HelperFill } from '$lib/project-draft/helper';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type Template = components['schemas']['TemplateView'];

/**
 * Creating a project needs `project.create`; anyone else gets the plain not-found page.
 *
 * The screen is one draft. It starts from the link: the helper's Edit link brings `?name=`, and
 * `?draft=<id>` opens a draft the helper filled in, kept on the server for this person
 * (`GET /api/projects/draft/{id}`; only the id is in the address). One that has expired, or is
 * not theirs, says so and the screen starts empty; one that already made a project goes to it.
 */
export const load: PageServerLoad = async ({ fetch, request, locals, url }) => {
	const cookie = request.headers.get('cookie');
	const caps = locals.me?.studio_caps ?? [];
	const invite = caps.includes('client.invite');
	let draft: ProjectDraft = startDraft({ name: url.searchParams.get('name') });
	let helper: HelperFill | null = null;
	let helperPreview: DraftPreview | null = null;
	let draftProblem = '';
	const id = url.searchParams.get('draft');
	if (id) {
		const res = await api(fetch, `/api/projects/draft/${encodeURIComponent(id)}`, { cookie }).catch(() => null);
		if (res?.ok) {
			const stored = (await res.json()) as HelperDraft;
			// A draft makes one project: once made, its link goes to that project.
			if (stored.project_id) redirect(303, `/projects/${stored.project_id}`);
			draft = structuredClone(stored.draft);
			helper = fillOf(stored);
			helperPreview = stored.preview;
		} else if (res?.status === 410) {
			draftProblem = 'That draft has expired: describe the project again, or fill in the page.';
		} else {
			draftProblem = 'That draft could not be opened. Describe the project again, or fill in the page.';
		}
	}
	// One empty row for the client person, ready to fill (an empty row is not sent).
	if (invite && !draft.client_people?.length) draft.client_people = [{ name: '', contact: '' }];
	// Clients and, for people in sales, prospects: picking a prospect makes it a client.
	const [companies, templates, days, preview] = await Promise.all([
		listCompanies(fetch, { cookie }),
		adminGet<Template[]>(fetch, request, '/api/templates'),
		// UX 10.10: the delivery picker hatches studio holidays.
		adminGet<{ holidays: string[] }>(fetch, request, '/api/calendar/days', { optional: true }),
		// The plan as it would be made, shown at once (the usual template and settings); a helper's
		// draft came with its own.
		helperPreview
			? Promise.resolve(helperPreview)
			: api(fetch, '/api/projects/draft/preview', {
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
		helper,
		draftProblem,
		can: {
			invite,
			assign: caps.includes('task.assign'),
			editPlan: caps.includes('milestone.edit'),
			share: caps.includes('version.share')
		}
	};
};
