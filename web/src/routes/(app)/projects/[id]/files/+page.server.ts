import type { BriefClient, BriefStudio, DeliveryClient, DeliveryStudio, SlotView } from '$lib/media/types';
import type { ClientProject, StudioMilestone, StudioProject } from '$lib/project/types';
import { projectCaps } from '$lib/project/versions';
import { projectGetter } from '$lib/project/versions-load';
import { loadClientHead, loadStudioHead } from '$lib/server/project-head';
import type { PageServerLoad } from './$types';

/** Every file of one project: the final files and the brief, for either side. The old addresses
 *  (/brief, /delivery) land here. */
export const load: PageServerLoad = async ({ fetch, request, params, locals, depends }) => {
	const me = locals.me!;
	const get = projectGetter(fetch, request, params.id, `/projects/${params.id}/files`);
	const caps = projectCaps(me, params.id);
	if (me.side === 'studio') {
		depends('app:versions');
		// The project first: one that is not theirs is the plain not-found page.
		const project = (await get<StudioProject>(''))!;
		const [milestones, delivery, brief, head] = await Promise.all([
			get<StudioMilestone[]>('/milestones'),
			get<DeliveryStudio>('/delivery'),
			get<BriefStudio>('/brief'),
			loadStudioHead(get, caps, !!locals.me?.preview_of)
		]);
		const milestone = milestones!.find((m) => m.kind === 'delivery') ?? null;
		// The delivery milestone's items, for numbering and checking new names (P-1).
		const slots =
			milestone && caps.has('version.view_internal')
				? ((await get<SlotView[]>(`/milestones/${encodeURIComponent(milestone.id)}/slots`, true)) ?? [])
				: [];
		return {
			side: 'studio' as const,
			id: params.id,
			head,
			name: project.name,
			archived: project.archived,
			previewing: !!me.preview_of,
			// UX 12.1: a freelancer (the only studio person with an end date) adds no brief files.
			freelancer: !!me.access_ends_on,
			deliveryMilestone: milestone ? { id: milestone.id, name: milestone.name } : null,
			slotNames: slots.map((s) => s.name),
			finals: delivery!.finals,
			downloads: delivery!.downloads,
			brief: brief!.files,
			can: {
				upload: caps.has('final.upload'),
				// A freelancer never releases to the client, whatever their role holds (the API refuses).
				release: caps.has('version.share') && !me.access_ends_on,
				// Plan 4 D23: the release dialog records the client's approval of the final review.
				record: caps.has('client_decision.record'),
				// A preview is read-only: the people list is read by a changing right, so it is not asked for.
				people: caps.has('client.invite') && !me.preview_of,
				// Renaming and removing items is `version.upload` in the API (slots routes).
				manageSlots: caps.has('version.upload'),
				// Studio downloads: before release with final.upload or files.view_internal; after
				// release final.download is enough (the API's rule).
				downloadAny: caps.has('final.upload') || caps.has('files.view_internal'),
				downloadReleased: caps.has('final.download'),
				uploadBrief: caps.has('brief.upload') && !project.archived && !me.preview_of && !me.access_ends_on,
				editAnyNote: caps.has('project.edit')
			}
		};
	}
	depends('app:client-progress');
	const project = (await get<ClientProject>(''))!;
	const [delivery, brief, head] = await Promise.all([
		get<DeliveryClient>('/delivery'),
		get<BriefClient>('/brief'),
		loadClientHead(get, fetch, request, me, params.id, { project })
	]);
	return {
		side: 'client' as const,
		id: params.id,
		head,
		name: project.name,
		userId: me.user_id as string,
		archived: project.archived,
		previewing: !!me.preview_of,
		deliveryDate: project.delivery_date ?? null,
		finals: delivery!.finals,
		// Finals the studio took back, with the reason the client reads (Plan 3B D11).
		withdrawn: delivery!.withdrawn ?? [],
		brief: brief!.files,
		canDownload: caps.has('final.download'),
		canUpload: caps.has('brief.upload') && !project.archived && !me.preview_of
	};
};
