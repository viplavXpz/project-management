import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import type { ClientProgress } from '$lib/home/types';
import type { ClientProject } from '$lib/project/types';
import type { PageServerLoad } from './$types';

/** Help: the articles and the walk-throughs. The projects a walk-through can be shown on come with it. A client also gets each project's studio contact and its feedback rounds. */
export const load: PageServerLoad = async ({ fetch, request, url, locals }) => {
	const cookie = request.headers.get('cookie');
	const res = await api(fetch, '/api/projects', { cookie });
	if (res.status === 401) redirect(303, `/sign-in?return_to=${encodeURIComponent(url.pathname + url.search)}`);
	if (!res.ok) error(500, 'Could not load projects');
	const list = (await res.json()) as (ClientProject & { id: string; name: string })[];
	const projects = list.map((p) => ({ id: p.id, name: p.name }));
	if (locals.me?.side !== 'client') return { projects, studioContacts: [] as StudioContact[] };
	// The studio contact of each of the client's projects (the same one the project page names).
	const studioContacts = (
		await Promise.all(
			list.map(async (p): Promise<StudioContact | null> => {
				try {
					const r = await api(fetch, `/api/projects/${encodeURIComponent(p.id)}/progress`, { cookie });
					if (!r.ok) return null;
					const progress = (await r.json()) as ClientProgress;
					return { id: p.id, name: p.name, contact: progress.contact ?? null, roundLimit: p.round_limit ?? null };
				} catch {
					return null;
				}
			})
		)
	).filter((x): x is StudioContact => x !== null);
	return { projects, studioContacts };
};

export interface StudioContact {
	id: string;
	name: string;
	contact: ClientProgress['contact'] | null;
	roundLimit: number | null;
}
