/**
 * Send brochure with nothing to send (CRM feedback, 14 Dec): greyed with the reason beside it,
 * and for whoever can fix it (the sales settings cap) the reason is a link to the brochure.
 */

/** Where the brochure template is edited (Sales settings, Email). */
export const BROCHURE_SETTINGS_HREF = '/settings/sales/email';

/** Why Send brochure is greyed, or null when there is a brochure to send. */
export function brochureBlock(ready: boolean, canEdit: boolean): { why: string; href: string | null } | null {
	if (ready) return null;
	return { why: 'The brochure has no file yet', href: canEdit ? BROCHURE_SETTINGS_HREF : null };
}
