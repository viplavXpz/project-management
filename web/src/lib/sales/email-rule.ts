/** The client's email rules (owner's decisions, 23 Dec 2026), as the server has them
 *  (`domain::sales::email`): Mail brochure (MB) and Meeting scheduled (MS) need the client's email,
 *  and "missing" means none, blank, or bounced (an opted-out email counts as present). Pure, so it
 *  runs in the unit tests; `EmailNeeded.svelte` draws the box. */

/** The statuses that need the client's email (by key). */
export const NEEDS_EMAIL = ['MB', 'MS'] as const;

/** Does setting `code` need the client's email? */
export function needsEmail(code: string | null | undefined): boolean {
	return !!code && (NEEDS_EMAIL as readonly string[]).includes(code);
}

/** Is the lead's email missing: none, blank, or bounced? */
export function emailMissing(p: { email?: string | null; email_bounced?: boolean | null }): boolean {
	return !!p.email_bounced || !(p.email ?? '').trim();
}

/** The email as the server keeps it (`clean_email`): trimmed and lower case; null when blank or
 *  not an email address (one @, a dot in the domain, no spaces or commas, at most 254 characters). */
export function cleanEmail(raw: string | null | undefined): string | null {
	const e = (raw ?? '').trim();
	if (!e || e.length > 254 || /[\s,]/.test(e) || [...e].some((c) => c.charCodeAt(0) < 32)) return null;
	const parts = e.split('@');
	if (parts.length !== 2) return null;
	const [local, domain] = parts;
	if (!local || !domain.includes('.') || domain.startsWith('.') || domain.endsWith('.')) return null;
	return e.toLowerCase();
}

/** The server's sentence when a save is refused for the email (`email_required`). */
export const EMAIL_REQUIRED_TEXT = "Add the client's email first: Mail brochure and Meeting scheduled need it.";

/** The box's label, and its line when the email on file bounced. */
export const EMAIL_LABEL = "Client's email";
export const BOUNCED_TEXT = 'The email on file bounced. Type a working one.';
/** Said wherever a typed email is not a full address (the outcome form, the card, Book meeting). */
export const EMAIL_INVALID = 'Type a full email address, like name@company.com.';

/** The box's label in a form where status `name` was chosen: "Client's email, needed for Mail
 *  brochure" (one short line; UI review, 23 Dec: the label named both statuses and wrapped). */
export function emailLabel(name: string | null | undefined): string {
	return name ? `${EMAIL_LABEL}, needed for ${name}` : EMAIL_LABEL;
}

/** The line beside a greyed Save while the email is still to be typed. */
export function emailWhy(typed: string): string {
	return typed.trim() ? EMAIL_INVALID : "Type the client's email first.";
}

/** What a form that sets a status shows and sends for the email: whether the box is drawn, whether
 *  the save may go, the email to send with it, and the "why" line. `refused`: the server said
 *  `email_required` (its copy of the lead had no email): the box shows whatever this page knew.
 *  `booked`: the address a meeting booked from the form invited (saved to the lead with the
 *  booking): the lead has an email, so nothing is asked, and nothing is sent again over it. */
export function emailStep(i: { code: string | null | undefined; email?: string | null; bounced?: boolean | null; typed: string; refused?: boolean; booked?: string | null }): {
	ask: boolean;
	ok: boolean;
	send: string | null;
	why: string;
} {
	if (i.booked) return { ask: false, ok: true, send: null, why: '' };
	const ask = needsEmail(i.code) && (emailMissing({ email: i.email, email_bounced: i.bounced }) || !!i.refused);
	if (!ask) return { ask: false, ok: true, send: null, why: '' };
	const send = cleanEmail(i.typed);
	return { ask: true, ok: send !== null, send, why: send ? '' : emailWhy(i.typed) };
}
