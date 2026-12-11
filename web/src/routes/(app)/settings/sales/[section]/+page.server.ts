import { error } from '@sveltejs/kit';
import { findSection } from '$lib/sales/settings/sections';
import type { PageServerLoad } from './$types';

/** A section this person may not see (or that does not exist) is the ordinary not-found page. */
export const load: PageServerLoad = async ({ parent, params }) => {
	const { me } = await parent();
	const section = findSection(me, params.section);
	if (!section) error(404, 'Not found');
	return { section };
};
