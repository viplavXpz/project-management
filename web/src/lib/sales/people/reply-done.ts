/** The lead page's reply banner (audit 23 Dec) and its "Mark reply done". Pure, so it runs in the
 *  unit tests; the lead page draws it. */

export const REPLY_DONE_LABEL = 'Mark reply done';

/** The Inbox Done body for the reply the banner names: its channel only (round 2, 24 Dec: Done
 *  also cleared the missed-call flag the banner never named), up to the newest reply shown. Null
 *  when no reply is on screen. */
export function replyDoneBody(p: { replied_on?: string | null; replied_at?: string | null }): { seen_at: string; channels: ('whatsapp' | 'email')[] } | null {
	if (!p.replied_at || (p.replied_on !== 'whatsapp' && p.replied_on !== 'email')) return null;
	return { seen_at: p.replied_at, channels: [p.replied_on] };
}
