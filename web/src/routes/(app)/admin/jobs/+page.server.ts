import { error } from '@sveltejs/kit';
import { adminGet } from '$lib/admin/load';
import type { JobView } from '$lib/media/types';
import type { PageServerLoad } from './$types';

/** Dead and failed background jobs (`settings.manage`; the API answers 404 to anyone else). */
export const load: PageServerLoad = async ({ fetch, request, parent }) => {
	const { me } = await parent();
	if (!me.studio_caps.includes('settings.manage')) error(404, 'Not found');
	const jobs = await adminGet<JobView[]>(fetch, request, '/api/admin/jobs?status=dead,failed');
	return { jobs: jobs ?? [], previewing: !!me.preview_of };
};
