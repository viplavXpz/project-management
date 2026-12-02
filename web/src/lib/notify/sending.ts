/**
 * Whether the portal really sends notifications (STUDIO-3). The text a studio person reads
 * about "is the client told?" must follow the sending configuration (`NOTIFY_EMAIL`,
 * `NOTIFY_WHATSAPP`), as the settings page already does, so it never says "nothing notifies
 * them" while mail is going out, nor promises mail while nothing is sent.
 */

export interface Sending {
	email: boolean;
	whatsapp: boolean;
}

let cached: Promise<Sending | null> | null = null;

/** The sending switches, read once per page load from the caller's own notification settings. A
 *  failed read is `null` (unknown): the words then stay on the safe side (the link is sent by hand). */
export function loadSending(f: typeof fetch = fetch): Promise<Sending | null> {
	cached ??= (async () => {
		try {
			// Loaded on use: the words below stay importable (and testable) without the client.
			const { api } = await import('$lib/api/client');
			const res = await api(f, '/api/me/notify');
			if (!res.ok) return null;
			const s = (await res.json()) as { email_live?: boolean; whatsapp_live?: boolean };
			return { email: s.email_live !== false, whatsapp: s.whatsapp_live !== false };
		} catch {
			return null;
		}
	})();
	return cached;
}

/** Forget what was read (tests). */
export function resetSending() {
	cached = null;
}

export const NOT_NOTIFIED = 'The client isn’t notified automatically yet. Send them the link.';

/** "The client is notified by email and WhatsApp.", or the old words when nothing is sent. */
export function clientNotified(s: Sending | null): string {
	if (s?.email && s.whatsapp) return 'The client is notified by email and WhatsApp.';
	if (s?.email) return 'The client is notified by email.';
	if (s?.whatsapp) return 'The client is notified on WhatsApp.';
	return NOT_NOTIFIED;
}

/** Whether the client is told by the portal at all. */
export const anyChannel = (s: Sending | null) => !!s && (s.email || s.whatsapp);

/** For a plan or a date-change request: what the studio still has to do by hand, if anything. */
export function planNotified(s: Sending | null): string {
	if (s?.email && s.whatsapp) return 'They are notified by email and WhatsApp.';
	if (s?.email) return 'They are notified by email.';
	if (s?.whatsapp) return 'They are notified on WhatsApp.';
	return 'Nothing notifies them yet: let them know on WhatsApp.';
}
