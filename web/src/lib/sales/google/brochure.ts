/**
 * "Email the brochure" (review, 17 Dec): offered with the "Brochure" template only once it has
 * its PDF (the lead page's `brochure_template_id`); otherwise greyed with the reason, a link for
 * whoever can add the PDF (the sales settings cap), as Send brochure was.
 */

/** Where the Brochure template and its PDF are edited. */
export const BROCHURE_SETTINGS_HREF = '/settings/sales/email';

export function emailBrochure(
	person: { brochure_template_id?: string | null },
	canEdit: boolean
): { ready: boolean; why: string | null; href: string | null } {
	if (person.brochure_template_id) return { ready: true, why: null, href: null };
	return canEdit
		? { ready: false, why: 'Add the brochure PDF in Sales settings > Email templates', href: BROCHURE_SETTINGS_HREF }
		: { ready: false, why: 'No brochure PDF yet. Ask the sales manager to add it.', href: null };
}
