import { error } from '@sveltejs/kit';
import { adminGet } from '$lib/admin/load';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type System = components['schemas']['SystemView'];

/** System health for Admins with `settings.manage` (the API answers 404 to anyone else). */
export const load: PageServerLoad = async ({ fetch, request, parent }) => {
	const { me } = await parent();
	if (!me.studio_caps.includes('settings.manage')) error(404, 'Not found');
	const system = await adminGet<System>(fetch, request, '/api/admin/system');
	return { system: system!, canTest: !me.preview_of };
};
