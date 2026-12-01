import { error } from '@sveltejs/kit';
import { adminGet } from '$lib/admin/load';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type Overview = components['schemas']['AdminNotifyView'];

/** Notification status for admins (`settings.manage` or `users.manage`; the API answers 404 to
 *  anyone else). The list of people who cannot be reached comes only with `users.manage`. */
export const load: PageServerLoad = async ({ fetch, request, parent }) => {
	const { me } = await parent();
	const caps = me.studio_caps;
	if (!caps.includes('settings.manage') && !caps.includes('users.manage')) error(404, 'Not found');
	const overview = await adminGet<Overview>(fetch, request, '/api/admin/notify');
	return {
		overview: overview!,
		canResume: caps.includes('settings.manage') && !me.preview_of
	};
};
