import type { ClientContact } from './types';

/** The mail link on the client's contact card: the subject names the project. */
export function contactMailto(contact: ClientContact, projectName: string): string | null {
	const email = contact.email?.trim();
	if (!email) return null;
	return `mailto:${email}?subject=${encodeURIComponent(`About ${projectName}`)}`;
}

/** First word of the name, for the button ("Email Lena"). */
export function firstName(name: string): string {
	return name.trim().split(/\s+/)[0] ?? name;
}

/** What the studio is told about the project's contact, or null when all is well. `shown` is the
 *  person the client sees instead (whoever started the project, else an Admin: review 11.1). */
export function contactWarning(
	contact: { name: string; active: boolean; eligible: boolean } | null | undefined,
	shown?: string | null
): string | null {
	const instead = shown ? ` Until then the client sees ${shown}.` : ' The client sees no name or button.';
	if (!contact) return `No client contact chosen.${instead}`;
	if (!contact.active) return `${contact.name} is deactivated: choose another contact.${instead}`;
	if (!contact.eligible) return `${contact.name} can no longer be the contact: choose another.${instead}`;
	return null;
}

/** The read-only contact line (round 4, 7.7): the contact's name, or no line at all when there is
 *  none, since `contactWarning` then says so in one sentence. */
export function contactLine(contact: { name: string } | null | undefined): string | null {
	return contact?.name ?? null;
}
