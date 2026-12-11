import { error } from '@sveltejs/kit';
import { adminAccess } from '$lib/admin/access';
import { adminGet } from '$lib/admin/load';
import type { components } from '$lib/api/schema';
import type { PageServerLoad } from './$types';

type AssistantSettings = components['schemas']['AssistantSettingsView'];

/** The AI helper's switch and limits, its own page now (it was a block on Health). The same gate
 *  as that block: `settings.manage` (Health read it only with `access.system`; the API answers 404
 *  to anyone else). Read-only in a preview, as on Health. */
export const load: PageServerLoad = async ({ fetch, request, parent }) => {
	const { me } = await parent();
	const access = adminAccess(me.studio_caps);
	if (!access.system) error(404, 'Not found');
	const settings = await adminGet<AssistantSettings>(fetch, request, '/api/assistant/settings');
	if (!settings) error(404, 'Not found');
	return { settings, readOnly: !!me.preview_of, width: 'read' as const };
};
