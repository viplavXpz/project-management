import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import type { BriefClient, BriefStudio } from '$lib/media/types';
import type { ClientProject, StudioProject } from '$lib/project/types';
import type { PageServerLoad } from './$types';

/** Brief and references of one project: the studio's or the client's view (D9). */
export const load: PageServerLoad = async ({ fetch, request, params, locals }) => {
	const cookie = request.headers.get('cookie');
	const base = `/api/projects/${encodeURIComponent(params.id)}`;
	const signIn = `/sign-in?return_to=${encodeURIComponent(`/projects/${params.id}/brief`)}`;

	async function get<T>(path: string): Promise<T> {
		const res = await api(fetch, `${base}${path}`, { cookie });
		if (res.status === 401) redirect(303, signIn);
		// Not found and not yours look the same.
		if (res.status === 404) error(404, 'Not found');
		if (!res.ok) error(500, 'Could not load the brief');
		return (await res.json()) as T;
	}

	const me = locals.me;
	// The client has one page for all files (redesign W2); what follows is the studio's.
	if (me?.side === 'client') redirect(307, `/projects/${params.id}/files#brief`);
	const caps = new Set<string>([...(me?.studio_caps ?? []), ...(me?.project_caps?.[params.id] ?? [])]);
	// The project first: a project that is not theirs is the plain not-found page.
	if (me?.side === 'studio') {
		const project = await get<StudioProject>('');
		const brief = await get<BriefStudio>('/brief');
		return {
			side: 'studio' as const,
			id: params.id,
			name: project.name,
			archived: project.archived,
			files: brief.files,
			canUpload: caps.has('brief.upload') && !project.archived,
			canEditAnyNote: caps.has('project.edit'),
			previewing: !!me?.preview_of
		};
	}
	// P-11/F-6: the client shape now says whether the project is archived (fix contract 6).
	// NOTE: switch to `ClientProject['archived']` once `npm run gen:api` regenerates the contract.
	const project = await get<ClientProject & { archived?: boolean }>('');
	const brief = await get<BriefClient>('/brief');
	const archived = project.archived === true;
	return {
		side: 'client' as const,
		id: params.id,
		name: project.name,
		archived,
		files: brief.files,
		canUpload: caps.has('brief.upload') && !archived,
		canEditAnyNote: false,
		previewing: !!me?.preview_of
	};
};
