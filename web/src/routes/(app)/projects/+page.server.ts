import { redirect } from '@sveltejs/kit';
import { landing } from '$lib/nav';
import { loadStudioProjects } from '$lib/server/studio-projects';
import type { PageServerLoad } from './$types';

/** The list of projects: the Projects item of the sidebar opens it for everyone who has the item (a Lead or
 *  Admin too; the home keeps its own Running list). A client has no list here; a sales-only person has no item. */
export const load: PageServerLoad = async ({ fetch, request, locals, url }) => {
	const me = locals.me!;
	const land = landing(me);
	if (land !== 'work' && land !== 'home') redirect(307, `/${url.search}`);
	return loadStudioProjects({ fetch, request, url });
};
