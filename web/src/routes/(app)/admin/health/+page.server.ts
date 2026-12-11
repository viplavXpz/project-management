import { error } from '@sveltejs/kit';
import { adminAccess } from '$lib/admin/access';
import { adminGet } from '$lib/admin/load';
import type { components } from '$lib/api/schema';
import type { JobView } from '$lib/media/types';
import type { PageServerLoad } from './$types';

type System = components['schemas']['SystemView'];
type Notify = components['schemas']['AdminNotifyView'];
type AssistantSettings = components['schemas']['AssistantSettingsView'];

/** Health: jobs, messages, system and backups in one page (Admins). Each part is read only with
 *  the permission its own API asks for (`settings.manage` for the system and the jobs,
 *  `settings.manage` or `users.manage` for the messages; the API answers 404 to anyone else). */
export const load: PageServerLoad = async ({ fetch, request, parent }) => {
	const { me } = await parent();
	const access = adminAccess(me.studio_caps);
	if (!access.health) error(404, 'Not found');
	const [system, jobs, notify, assistant] = await Promise.all([
		access.system ? adminGet<System>(fetch, request, '/api/admin/system') : null,
		access.system ? adminGet<JobView[]>(fetch, request, '/api/admin/jobs?status=dead,failed') : null,
		access.messages ? adminGet<Notify>(fetch, request, '/api/admin/notify') : null,
		access.system ? adminGet<AssistantSettings>(fetch, request, '/api/assistant/settings') : null
	]);
	return {
		system,
		jobs: jobs ?? [],
		notify,
		assistant,
		canAct: access.system && !me.preview_of,
		canResume: access.system && !me.preview_of,
		width: 'read' as const
	};
};
