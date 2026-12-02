import { redirect } from '@sveltejs/kit';
import { landing } from '$lib/nav';
import { loadStudioProjects } from '$lib/server/studio-projects';
import type { PageServerLoad } from './$types';

/** The artists' list of projects. For everyone else the home has it. */
export const load: PageServerLoad = async ({ fetch, request, locals, url }) => {
	const me = locals.me!;
	if (landing(me) !== 'work') redirect(307, `/${url.search}`);
	return loadStudioProjects({ fetch, request, url }, me.studio_caps);
};
