/** Lane E's API shapes (the generated contract has them too; these keep the folder standalone). */
import type { EmptyField, TemplateChoice } from './composer';

export type GoogleState = 'not_set_up' | 'not_connected' | 'connected' | 'needs_reconnect';

export type GoogleStatus = { state: GoogleState | string; email?: string | null };

export type EmailMessage = {
	id: string;
	direction: 'in' | 'out' | string;
	from: string;
	to: string[];
	at: string;
	snippet: string;
	body_text: string;
	has_attachments: boolean;
};

export type EmailThread = { id: string; subject: string; last_at: string; mine: boolean; messages: EmailMessage[] };

export type EmailView = {
	can_send: boolean;
	why_not?: string | null;
	name: string;
	address?: string | null;
	google: GoogleStatus;
	/** Codes with no value for this person: one in the email with no fallback stops Send. */
	empty_fields?: EmptyField[];
	threads: EmailThread[];
	templates: TemplateChoice[];
};

export type Meeting = {
	id: string;
	person_id: string;
	rep_id: string;
	at: string;
	minutes: number;
	meet_url?: string | null;
	state: 'booked' | 'cancelled' | string;
	attendees: string[];
	/** Who was invited, named: the client, the organizer (the rep) and the colleagues. */
	guests?: MeetingGuest[];
	mine: boolean;
	rep_time_zone: string;
	copy_text: string;
	/** The reminders the lead will get, soonest first. */
	reminders?: MeetingReminder[];
};

export type MeetingReminder = { id: string; at: string; channel: 'whatsapp' | 'email' | string; label: string };

export type TeamMember = { id: string; name: string };

export type MeetingGuest = { name: string; email?: string | null; role: 'client' | 'organizer' | 'team' | string };

export type MeetingList = {
	person_time_zone?: string | null;
	/** The lead's name and the address the invitation goes to (none: missing or bounced). */
	person_name?: string;
	person_email?: string | null;
	/** The lead opted out of email or asked not to be contacted: no invitation can go. */
	person_opted_out?: boolean;
	meetings: Meeting[];
	team: TeamMember[];
};

/** One file of an email template (17 Dec: the brochure is the "Brochure" template's PDF). */
export type TemplateFile = { id: string; file_name: string; content_type: string; bytes: number };

export type TemplateRow = {
	id: string;
	name: string;
	subject: string;
	body: string;
	active: boolean;
	/** Its files, in the order they were added (added and removed on their own, at once). */
	files: TemplateFile[];
	/** The template an Email next action opens with (CRM feedback, 14 Dec). */
	for_follow_ups?: boolean;
	/** Which leads it is for; absent means both. */
	market?: 'india' | 'international' | 'both';
};

/** Where Connect Google starts, coming back to `returnTo` (a sales page). */
export function connectHref(returnTo: string): string {
	return `/api/sales/google/connect?return_to=${encodeURIComponent(returnTo)}`;
}

/** What `?google=<outcome>` on the page we came back to means. */
export const OUTCOME: Record<string, { text: string; ok: boolean }> = {
	connected: { text: 'Google is connected. Email and meetings now use your own account.', ok: true },
	declined: { text: 'Google was not connected: the access was not allowed.', ok: false },
	wrong_account: {
		text: 'That Google account is not the one you sign in with here. Connect your work account.',
		ok: false
	},
	missing_access: {
		text: 'Google was not connected: allow all three kinds of access (send mail, read mail, calendar).',
		ok: false
	},
	not_set_up: { text: 'Email is not set up yet.', ok: false },
	failed: { text: 'Google could not be connected. Try again.', ok: false }
};
