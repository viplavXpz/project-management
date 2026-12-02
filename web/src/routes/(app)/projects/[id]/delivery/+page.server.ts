import { error, redirect } from '@sveltejs/kit';
import { api } from '$lib/api/client';
import type { DeliveryClient, DeliveryStudio, SlotView } from '$lib/media/types';
import type { ClientProject, StudioMilestone, StudioProject } from '$lib/project/types';
import type { PageServerLoad } from './$types';

/** Final delivery of one project (D8): the studio's masters, release and download log, or the
 *  client's released finals and the ones the studio took back. */
export const load: PageServerLoad = async ({ fetch, request, params, locals }) => {
	const cookie = request.headers.get('cookie');
	const base = `/api/projects/${encodeURIComponent(params.id)}`;
	const signIn = `/sign-in?return_to=${encodeURIComponent(`/projects/${params.id}/delivery`)}`;

	async function get<T>(path: string): Promise<T> {
		const res = await api(fetch, `${base}${path}`, { cookie });
		if (res.status === 401) redirect(303, signIn);
		if (res.status === 404) error(404, 'Not found');
		if (!res.ok) error(500, 'Could not load the delivery');
		return (await res.json()) as T;
	}

	const me = locals.me;
	// The client has one page for all files (redesign W2); what follows is the studio's.
	if (me?.side === 'client') redirect(307, `/projects/${params.id}/files#finals`);
	const caps = new Set<string>([...(me?.studio_caps ?? []), ...(me?.project_caps?.[params.id] ?? [])]);
	const previewing = !!me?.preview_of;

	if (me?.side === 'studio') {
		const project = await get<StudioProject>('');
		const [milestones, delivery] = await Promise.all([
			get<StudioMilestone[]>('/milestones'),
			get<DeliveryStudio>('/delivery')
		]);
		const deliveryMilestone = milestones.find((m) => m.kind === 'delivery') ?? null;
		// The delivery milestone's items, for numbering and checking new master names (P-1).
		let slotNames: string[] = [];
		if (deliveryMilestone && caps.has('version.view_internal')) {
			const res = await api(fetch, `${base}/milestones/${encodeURIComponent(deliveryMilestone.id)}/slots`, { cookie });
			if (res.ok) slotNames = ((await res.json()) as SlotView[]).map((s) => s.name);
		}
		return {
			slotNames,
			side: 'studio' as const,
			id: params.id,
			name: project.name,
			archived: project.archived,
			previewing,
			deliveryMilestone: deliveryMilestone ? { id: deliveryMilestone.id, name: deliveryMilestone.name } : null,
			finals: delivery.finals,
			downloads: delivery.downloads,
			can: {
				upload: caps.has('final.upload'),
				release: caps.has('version.share'),
				// Plan 4 D23: the release dialog records the client's approval of the final review.
				record: caps.has('client_decision.record'),
				// Renaming and removing items is `version.upload` in the API (slots routes).
				manageSlots: caps.has('version.upload'),
				// Studio downloads of masters: before release with final.upload or
				// files.view_internal; after release final.download is enough (the API's rule).
				downloadAny: caps.has('final.upload') || caps.has('files.view_internal'),
				downloadReleased: caps.has('final.download')
			}
		};
	}

	const project = await get<ClientProject>('');
	const delivery = await get<DeliveryClient>('/delivery');
	return {
		side: 'client' as const,
		id: params.id,
		name: project.name,
		previewing,
		finals: delivery.finals,
		// Finals the studio took back, with the reason the client reads (Plan 3B D11).
		withdrawn: delivery.withdrawn ?? [],
		canDownload: caps.has('final.download')
	};
};
