/** What the studio is told about the project's contact, or null when all is well. */
export function contactWarning(
	contact: { name: string; active: boolean; eligible: boolean } | null | undefined
): string | null {
	if (!contact) return 'No client contact: the client sees no name or button.';
	if (!contact.active) return `${contact.name} is deactivated: choose another contact.`;
	if (!contact.eligible) return `${contact.name} can no longer be the contact: choose another.`;
	return null;
}
