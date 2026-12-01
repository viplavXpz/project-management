import { error } from '@sveltejs/kit';
import { canReadCorrectionHelp } from '$lib/help/links';
import { parse } from '$lib/help/markdown';
// The document lives with the other operations documents; the web image copies it to the same
// relative place (deploy/web.Dockerfile), so this one file is the only copy.
import doc from '../../../../../../docs/operations/correcting-recorded-decisions.md?raw';
import type { PageServerLoad } from './$types';

/** "How to correct a decision recorded by mistake" (Plan 8 H4, D10), linked from the audit
 *  log's "Recorded for the client" entries, the studio history page and the record-limit
 *  sentence. For Admins (`audit.view`) and the people who record decisions
 *  (`client_decision.record`, gate P-1); anyone else gets the plain not-found page. */
export const load: PageServerLoad = async ({ parent }) => {
	const { me } = await parent();
	if (!canReadCorrectionHelp(me?.studio_caps)) error(404, 'Not found');
	return { blocks: parse(doc), canAudit: me.studio_caps.includes('audit.view') };
};
