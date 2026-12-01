import { error } from '@sveltejs/kit';
import { parse } from '$lib/help/markdown';
// The document lives with the other operations documents; the web image copies it to the same
// relative place (deploy/web.Dockerfile), so this one file is the only copy.
import doc from '../../../../../../../docs/operations/correcting-recorded-decisions.md?raw';
import type { PageServerLoad } from './$types';

/** "How to correct a decision recorded by mistake" (Plan 8 H4, D10), linked from the audit
 *  log's "Recorded for the client" entries; Admins (`audit.view`), like the audit log. */
export const load: PageServerLoad = async ({ parent }) => {
	const { me } = await parent();
	if (!me.studio_caps.includes('audit.view')) error(404, 'Not found');
	return { blocks: parse(doc) };
};
