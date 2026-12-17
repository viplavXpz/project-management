/**
 * The email composer's rules (the Email tab). Kept free of Svelte so the unit tests run them.
 */
import type { TemplateFile } from './types';

/** A template as `GET /api/sales/email/{person_id}` gives it: already filled for the person. */
export type TemplateChoice = {
	id: string;
	name: string;
	subject: string;
	body: string;
	unknown_tokens: string[];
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

/** Why Send is disabled, or null when it can go. */
export function sendBlock(
	view: { can_send: boolean; why_not?: string | null },
	draft: { subject: string; body: string }
): string | null {
	if (!view.can_send) return WHY_NOT[view.why_not ?? ''] ?? 'Email cannot be sent to this person.';
	if (draft.subject.trim() === '') return 'Add a subject.';
	if (draft.body.trim() === '') return 'Write a message.';
	return null;
}

/** A template would replace words the rep typed (anything but what the last template put there,
 *  untouched): ask first (review, 17 Dec). */
export function overwritesDraft(current: { subject: string; body: string }, applied: { subject: string; body: string } | null): boolean {
	if (current.subject.trim() === '' && current.body.trim() === '') return false;
	if (!applied) return true;
	return current.subject !== applied.subject || current.body !== applied.body;
}

/** The Email box can open its composer: a view, Google connected, the person can be emailed and
 *  nothing else rules email out. A template asked for is dropped otherwise (review, 17 Dec). */
export function emailBoxOpen(
	view: { can_send: boolean; why_not?: string | null; google: { state: string } } | null,
	off: string
): boolean {
	if (!view || off) return false;
	if (view.google.state !== 'connected') return false;
	return view.can_send || !['no_email', 'opted_out', 'bounced'].includes(view.why_not ?? '');
}
