import { error } from '@sveltejs/kit';
import { findSection } from '$lib/sales/settings/sections';
import type { PageServerLoad } from './$types';

/** The sections drawn at the wide width (rulings R30, R33): lists of templates and Team's list of
 *  people. The rest are forms, at the reading width. */
const WIDE = new Set(['team', 'whatsapp', 'email']);

/** A section this person may not see (or that does not exist) is the ordinary not-found page. */
export const load: PageServerLoad = async ({ parent, params }) => {
	const { me } = await parent();
	const section = findSection(me, params.section);
	if (!section) error(404, 'Not found');
	// One width for all eight pages (the studio's settings-list width), so the title never moves between them.
	return { section, width: 'list' as const };
};
