/** Lane E's API shapes (the generated contract has them too; these keep the folder standalone). */
import { shortWhen } from '$lib/format';
import type { EmptyField, TemplateChoice } from './composer';

export type GoogleState = 'not_set_up' | 'not_connected' | 'connected' | 'needs_reconnect';

export type GoogleStatus = {
	state: GoogleState | string;
	email?: string | null;
	/** When the mailbox was last checked successfully; none yet just after Connect. */
	checked_at?: string | null;
};

/** A mailbox not checked for this long is late: replies are not reaching the portal. */
export const MAIL_CHECK_LATE_MS = 60 * 60 * 1000;

/** "Mail last checked Thu 24 Dec, 10:30." for a connected account, and whether it is late
 *  (round 2, 5.3: one bad message stopped a rep's mail check and nobody was told). */
export function mailCheckLine(status: GoogleStatus, now: Date = new Date(), zone?: string): { text: string; late: boolean } | null {
	if (status.state !== 'connected') return null;
	if (!status.checked_at) return { text: 'Your mail has not been checked yet. It is checked every few minutes.', late: false };
	const at = new Date(status.checked_at);
	const when = shortWhen(at, zone, now);
	const late = now.getTime() - at.getTime() > MAIL_CHECK_LATE_MS;
	return late
		? { text: `Your mail was last checked ${when}. Replies from your leads may be missing; an Admin has been told.`, late: true }
		: { text: `Mail last checked ${when}.`, late: false };
}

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
	/** Google confirmed the booking. A booked meeting that is not is a reservation whose answer
	 *  never came: Book again or cancel it (round 3, 5.2). */
	confirmed?: boolean;
	/** After a move only: whether Google sent the guests the new time. */
	invitation_sent?: boolean | null;
	attendees: string[];
	/** Who was invited, named: the client, the organizer (the rep), the colleagues and any extra
	 *  guests (`guest`, named by their address). */
	guests?: MeetingGuest[];
	/** The caller can move or cancel it: their calendar, or they booked it for that rep. */
	mine: boolean;
	/** On the caller's own calendar (they are the organizer). */
	on_my_calendar?: boolean;
	/** After a booking: the lead's rep, when their Google isn't connected, so it was made on the
	 *  caller's calendar instead. */
	owner_not_connected?: string | null;
	rep_time_zone: string;
	copy_text: string;
	/** The reminders the lead will get, soonest first. */
	reminders?: MeetingReminder[];
	/** In the list only: Google Calendar has another time, or the meeting was cancelled there
	 *  (30 Dec). Absent when they agree or Google could not be asked. */
	google_change?: MeetingGoogleChange | null;
};

/** What Google Calendar has for a meeting, when it is not what the portal has. */
export type MeetingGoogleChange = { cancelled: boolean; at?: string | null; minutes?: number | null };

export type MeetingReminder = { id: string; at: string; channel: 'whatsapp' | 'email' | string; label: string };

/** A sales colleague who can be invited, with the address the invitation goes to. */
export type TeamMember = { id: string; name: string; email?: string | null };

export type MeetingGuest = { name: string; email?: string | null; role: 'client' | 'organizer' | 'team' | 'guest' | string };

export type MeetingList = {
	person_time_zone?: string | null;
	/** The lead's name and the address the invitation goes to (none: missing or bounced). */
	person_name?: string;
	person_email?: string | null;
	/** The lead opted out of email or asked not to be contacted: no invitation can go. */
	person_opted_out?: boolean;
	meetings: Meeting[];
	team: TeamMember[];
	/** Who organizes what the caller books: the caller, or the lead's rep (`for_rep`). */
	organizer?: TeamMember;
	/** What the caller books goes on the organizer's calendar, not their own. */
	for_rep?: boolean;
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
