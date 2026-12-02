import { redirect } from '@sveltejs/kit';
import type { BriefClient, DeliveryClient } from '$lib/media/types';
import type { ClientProject } from '$lib/project/types';
import { projectCaps } from '$lib/project/versions';
import { projectGetter } from '$lib/project/versions-load';
import type { PageServerLoad } from './$types';

/** Every file of one project for the client: the final files and the brief. The old addresses
 *  (/brief, /delivery) land here. The studio keeps its own pages. */
export const load: PageServerLoad = async ({ fetch, request, params, locals, depends }) => {
	const me = locals.me!;
	if (me.side === 'studio') redirect(307, `/projects/${params.id}/brief`);
	depends('app:client-progress');
	const get = projectGetter(fetch, request, params.id, `/projects/${params.id}/files`);
	const caps = projectCaps(me, params.id);
	const project = (await get<ClientProject>(''))!;
	const [delivery, brief] = await Promise.all([get<DeliveryClient>('/delivery'), get<BriefClient>('/brief')]);
	return {
		id: params.id,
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
