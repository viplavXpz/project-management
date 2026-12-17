/**
 * "Email the brochure" (17 Dec 2026): the lead page's menu and the outcome form ask the Email box
 * to start from a template (the "Brochure" template, with its PDF). The Email composer of that
 * person takes the request once, when it is drawn with its templates within a few seconds. The
 * page asks only when the lead can be emailed; when the box cannot open (Google not connected),
 * the request lapses and never fills the box out of the blue later.
 */

/** How long a request waits for the Email box: it is taken at once or not at all, never applied
 *  out of the blue later (review, 17 Dec). */
export const REQUEST_TTL_MS = 10_000;

const pending = $state<{ personId: string | null; templateId: string | null; at: number }>({ personId: null, templateId: null, at: 0 });

/** Ask the Email box of `personId` to start from `templateId`. */
export function requestTemplate(personId: string, templateId: string, now: number = Date.now()): void {
	pending.personId = personId;
	pending.templateId = templateId;
	pending.at = now;
}

/** The template asked for `personId`, if any and still fresh (reactive: read it inside an
 *  effect). */
export function requestedTemplate(personId: string, now: number = Date.now()): string | null {
	if (pending.personId !== personId || now - pending.at > REQUEST_TTL_MS) return null;
	return pending.templateId;
}

/** The request was taken (or is no longer wanted). */
export function clearRequest(): void {
	pending.personId = null;
	pending.templateId = null;
	pending.at = 0;
}
