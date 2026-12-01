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

/** What the studio is told about the project's contact, or null when all is well. */
export function contactWarning(
	contact: { name: string; active: boolean; eligible: boolean } | null | undefined
): string | null {
	if (!contact) return 'No client contact: the client sees no name or button.';
	if (!contact.active) return `${contact.name} is deactivated: choose another contact.`;
	if (!contact.eligible) return `${contact.name} can no longer be the contact: choose another.`;
	return null;
}
