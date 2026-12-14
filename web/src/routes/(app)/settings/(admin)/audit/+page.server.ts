import { error, redirect } from '@sveltejs/kit';
import { adminGet } from '$lib/admin/load';
import { api } from '$lib/api/client';
import { filtersFromParams, filtersToParams } from '$lib/audit/filters';
import type { AuditPage } from '$lib/audit/types';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type User = components['schemas']['AdminUserView'];
interface ProjectOption {
	id: string;
	code: string;
	name: string;
}

/** The Admin audit log (`audit.view`; the API answers 404 to anyone else). The URL holds the
 *  filters, so a link from an alert opens pre-filtered. */
export const load: PageServerLoad = async ({ fetch, request, parent, url }) => {
	const { me } = await parent();
	if (!me.studio_caps.includes('audit.view')) error(404, 'Not found');
	const filters = filtersFromParams(url.searchParams);
	const query = filtersToParams(filters).toString();
	const cookie = request.headers.get('cookie');

	const res = await api(fetch, `/api/admin/audit${query ? `?${query}` : ''}`, { cookie });
	if (res.status === 401) {
		redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname + url.search)}`);
	}
	if (res.status === 404) error(404, 'Not found');
	let page: AuditPage = { rows: [], next: null };
	let rangeProblem = false;
	if (res.status === 422) rangeProblem = true;
	else if (!res.ok) error(500, 'Could not load the audit log');
	else page = (await res.json()) as AuditPage;

	// The person and project selects. People need `users.manage`: without it the select is
	// hidden, and the filter still works from a link.
	const users = await adminGet<User[]>(fetch, request, '/api/admin/users', { optional: true });
	const projectsRes = await api(fetch, '/api/projects?include_archived=true', { cookie });
	const projects = projectsRes.ok ? ((await projectsRes.json()) as ProjectOption[]) : [];

	return {
		filters,
		query,
		page,
		rangeProblem,
		previewing: !!me.preview_of,
		people: users
			? users.map((u) => ({
					id: u.id,
					name: u.display_name,
					side: u.side,
					deactivated: u.status === 'deactivated'
				}))
			: null,
		projects: projects.map((p) => ({ id: p.id, code: p.code, name: p.name }))
	};
};
