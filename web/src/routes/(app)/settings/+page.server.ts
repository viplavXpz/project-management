import { error, redirect } from '@sveltejs/kit';
import { settingsGroups } from '$lib/shell/items';
import type { PageServerLoad } from './$types';

/** `/settings` (and the old `/admin`, which redirects here) opens the first settings page this
 *  person may see: the first item of their Settings menu (UI redesign, "Settings at its own
 *  addresses"). Everyone has Notifications today; someone with no page at all gets Not found. */
export const load: PageServerLoad = async ({ parent }) => {
	const { me } = await parent();
	const first = settingsGroups(me, '/settings')[0]?.items[0];
	if (!first) error(404, 'Not found');
	redirect(307, first.href);
};
