/**
 * "Email the brochure" (17 Dec 2026): the lead page's menu and the outcome form ask the Email box
 * to start from a template (the "Brochure" template, with its PDF). The Email composer of that
 * person takes the request once, the next time it is drawn with its templates.
 */

const pending = $state<{ personId: string | null; templateId: string | null }>({ personId: null, templateId: null });

/** Ask the Email box of `personId` to start from `templateId`. */
export function requestTemplate(personId: string, templateId: string): void {
	pending.personId = personId;
	pending.templateId = templateId;
}

/** The template asked for `personId`, if any (reactive: read it inside an effect). */
export function requestedTemplate(personId: string): string | null {
	return pending.personId === personId ? pending.templateId : null;
}

/** The request was taken (or is no longer wanted). */
export function clearRequest(): void {
	pending.personId = null;
	pending.templateId = null;
}
