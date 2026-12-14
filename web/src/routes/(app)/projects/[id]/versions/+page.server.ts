import type { SlotView, VersionClient, VersionStudio } from '$lib/media/types';
import type { ClientMilestone, ClientProject, StudioMilestone, StudioProject } from '$lib/project/types';
import { projectGetter } from '$lib/project/versions-load';
import { projectCaps } from '$lib/project/versions';
import { loadClientHead, loadStudioHead } from '$lib/server/project-head';
import type { PageServerLoad } from './$types';

interface MediaSettings {
	watermark_enabled: boolean;
}

/**
 * A project's versions. The studio sees every version it may view (internal ones too, with
 * `version.view_internal`), each milestone's items (slots) and the media settings; the client
 * sees only versions shared with them, in the client shape (client numbers, item names, no file
 * names or people).
 */
export const load: PageServerLoad = async ({ fetch, request, params, locals, depends }) => {
	depends('app:versions');
	const get = projectGetter(fetch, request, params.id, `/projects/${params.id}/versions`);
	const caps = projectCaps(locals.me, params.id);

	if (locals.me?.side === 'studio') {
		const project = (await get<StudioProject>(''))!;
		const [milestones, versions, settings, head] = await Promise.all([
			get<StudioMilestone[]>('/milestones').then((x) => x ?? []),
			get<VersionStudio[]>('/versions', true).then((x) => x ?? []),
			get<MediaSettings>('/media-settings', true),
			loadStudioHead(get, caps, !!locals.me?.preview_of)
		]);
		// Each milestone's items, for adding a file to an item the milestone already has.
		const slots: Record<string, SlotView[]> = {};
		if (caps.has('version.view_internal') && caps.has('version.upload')) {
			const lists = await Promise.all(
				milestones.map((m) => get<SlotView[]>(`/milestones/${m.id}/slots`, true).then((x) => x ?? []))
			);
			milestones.forEach((m, i) => (slots[m.id] = lists[i]));
		}
		return {
			side: 'studio' as const,
			id: params.id,
			head,
			project,
			milestones,
			versions,
			settings,
			slots,
			can: [...caps],
			// Preview-as is viewing only (P-15): the page offers no writes.
			previewing: !!locals.me?.preview_of
		};
	}

	const project = (await get<ClientProject>(''))!;
	const [milestones, versions, head] = await Promise.all([
		get<ClientMilestone[]>('/milestones').then((x) => x ?? []),
		get<VersionClient[]>('/versions', true).then((x) => x ?? []),
		loadClientHead(get, fetch, request, locals.me ?? {}, params.id, { project })
	]);
	return { side: 'client' as const, id: params.id, head, project, milestones, versions, can: [...caps], previewing: !!locals.me?.preview_of };
};
