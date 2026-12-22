/**
 * The email composer's rules (the Email tab). Kept free of Svelte so the unit tests run them.
 */
import { linkProblem } from './links';
import { emailTokens } from './template-codes';
import type { TemplateFile } from './types';

/** A template as `GET /api/sales/email/{person_id}` gives it: already filled for the person. */
export type TemplateChoice = {
	id: string;
	name: string;
	subject: string;
	body: string;
	unknown_tokens: string[];
	/** Codes with no value for this person and no fallback (left as written in the text). */
	empty_tokens?: string[];
	/** The template an Email next action opens with (CRM feedback, 14 Dec). */
	for_follow_ups?: boolean;
	/** Its files: they go with the email unless the rep takes one off (17 Dec). */
	files: TemplateFile[];
};

export type Draft = {
	subject: string;
	body: string;
	templateId: string | null;
	warning: string | null;
	/** The template's files that go with this email. */
	files: TemplateFile[];
};

/** Why email cannot go, in the portal's words. */
export const WHY_NOT: Record<string, string> = {
	not_set_up: 'Email is not set up yet.',
	not_connected: 'Connect Google to send email from your own address.',
	needs_reconnect: 'Google stopped accepting the connection. Reconnect Google.',
	no_email: 'This person has no email address.',
	opted_out: 'This person asked not to be emailed.',
	bounced: 'Email to this address bounced.'
};

/** The warning line for tokens the tool could not fill, or null. */
export function unknownWarning(tokens: string[]): string | null {
	if (tokens.length === 0) return null;
	const list = tokens.map((t) => `{{${t}}}`).join(', ');
	return tokens.length === 1
		? `This template has a part the tool cannot fill: ${list}. Change it before sending.`
		: `This template has parts the tool cannot fill: ${list}. Change them before sending.`;
}

/** Choosing a template fills the subject and the body, and puts its files on the email. */
export function applyTemplate(t: TemplateChoice): Draft {
	return { subject: t.subject, body: t.body, templateId: t.id, warning: unknownWarning(t.unknown_tokens), files: [...(t.files ?? [])] };
}

/** The send request: the template's files that are still on the email go with it. */
export function sendRequest(d: { subject: string; body: string; templateId: string | null; files: TemplateFile[] }, threadId: string | null) {
	return {
		subject: d.subject.trim(),
		body: d.body,
		...(threadId ? { thread_id: threadId } : {}),
		...(d.templateId ? { template_id: d.templateId, attachment_ids: d.files.map((f) => f.id) } : {})
	};
}

/** A code that has no value for this person (or for the rep), with the sentence that says so. */
export type EmptyField = { code: string; label: string; message: string };

/** What the draft cannot go out with: the first code in it that has no value for this person and
 *  no fallback, as the server's sentence. `null` when every code has a value or a fallback.
 *  Reads the codes as the server does, so a code typed by hand counts too. */
export function emptyFieldBlock(empty: EmptyField[], draft: { subject: string; body: string }): string | null {
	if (empty.length === 0) return null;
	const used = [...emailTokens(draft.subject), ...emailTokens(draft.body)];
	for (const e of empty) {
		if (used.some((u) => u.code === e.code && u.fallback === undefined)) return e.message;
	}
	return null;
}

/** Said when the page does not know which codes are empty: it fails closed, nothing is sent. */
export const FIELDS_UNCHECKED = 'We could not check the merge fields of this email. Reload the page and try again.';

/** The sentence for a send the server refused with `empty_merge_field`: its own words when it
 *  gave them. */
export function emptyFieldRefusal(body: { message?: string; label?: string } | null): string {
	if (body?.message) return body.message;
	return body?.label ? `${body.label} is empty for this lead. Fill it in or add a fallback.` : FIELDS_UNCHECKED;
}

/** Why Send is disabled, or null when it can go. A code with no value and no fallback stops it,
 *  and so does a page that does not know (`empty_fields` missing): it fails closed. A link with
 *  no words or no full `http`/`https` address stops it too. */
export function sendBlock(
	view: { can_send: boolean; why_not?: string | null; empty_fields?: EmptyField[] },
	draft: { subject: string; body: string }
): string | null {
	if (!view.can_send) return WHY_NOT[view.why_not ?? ''] ?? 'Email cannot be sent to this person.';
	if (draft.subject.trim() === '') return 'Add a subject.';
	if (draft.body.trim() === '') return 'Write a message.';
	if (!Array.isArray(view.empty_fields)) return FIELDS_UNCHECKED;
	return (
		emptyFieldBlock(view.empty_fields, draft) ??
		linkProblem(
			draft.body,
			view.empty_fields.map((f) => f.code)
		)
	);
}

/** A template would replace words the rep typed (anything but what the last template put there,
 *  untouched): ask first (review, 17 Dec). */
export function overwritesDraft(current: { subject: string; body: string }, applied: { subject: string; body: string } | null): boolean {
	if (current.subject.trim() === '' && current.body.trim() === '') return false;
	if (!applied) return true;
	return current.subject !== applied.subject || current.body !== applied.body;
}
