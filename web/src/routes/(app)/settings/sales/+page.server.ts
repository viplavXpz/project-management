import { error, redirect } from '@sveltejs/kit';
import { defaultSection } from '$lib/sales/settings/sections';
import type { PageServerLoad } from './$types';

/** `/settings/sales` (the old `/sales/settings` redirects here) opens the first section this person may see. */
export const load: PageServerLoad = async ({ parent }) => {
	const { me } = await parent();
	const first = defaultSection(me);
	if (!first) error(404, 'Not found');
	redirect(307, `/settings/sales/${first.slug}`);
};
