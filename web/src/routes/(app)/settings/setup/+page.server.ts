import { error } from '@sveltejs/kit';
import { adminGet } from '$lib/admin/load';
import type { components } from '$lib/api/schema';
import { mayOpenSetup, normalize } from '$lib/setup/setup';
import type { PageServerLoad } from './$types';

/** Settings > System > Setup: the person's whole checklist (spec Part 3). Ruling R24: only for
 *  holders of `sales.settings`, `users.manage` or `settings.manage`; anyone else (a rep, whose one
 *  item is in the sidebar's block) gets the ordinary not-found page. `GET /api/setup` answers only
 *  the items this person may see. Read-only in a preview (a GET; hiding the block is not offered). */
export const load: PageServerLoad = async ({ fetch, request, parent }) => {
	const { me } = await parent();
	if (!mayOpenSetup(me)) error(404, 'Not found');
	const view = await adminGet<components['schemas']['SetupView']>(fetch, request, '/api/setup');
	if (!view) error(404, 'Not found');
	return { items: view.items.map(normalize), readOnly: !!me.preview_of, width: 'read' as const };
};
