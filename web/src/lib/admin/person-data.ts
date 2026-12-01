/** Personal data wording (Plan 8 H5): pure, so it is unit-tested. */

/** The name an erased person is shown under (the API's `db::privacy::FORMER_*`). */
export function anonymousName(side: string): string {
	return side === 'client' ? 'Former client member' : 'Former studio member';
}

/**
 * Whether an Admin-list row is an erased person: deactivated with no email and no phone (only an
 * erasure leaves a person without any contact; the database refuses it otherwise).
 */
export function isErased(u: { status: string; email?: string | null; phone?: string | null }): boolean {
	return u.status === 'deactivated' && !u.email && !u.phone;
}

/** Where an Admin downloads a person's data (a JSON attachment from the API). */
export function exportHref(userId: string): string {
	return `/api/admin/people/${encodeURIComponent(userId)}/data-export`;
}

/** Where an Admin removes one agreement note of a person's projects (gate C-12). */
export function redactNoteHref(userId: string, noteId: string): string {
	return `/api/admin/people/${encodeURIComponent(userId)}/notes/${encodeURIComponent(noteId)}/redact`;
}

/** Where an Admin clears a person's sign-in lock (gate P-2). */
export function clearLockHref(userId: string): string {
	return `/api/admin/people/${encodeURIComponent(userId)}/clear-sign-in-lock`;
}

/** The toast after clearing a sign-in lock: whether there was anything to clear. */
export function lockClearedText(name: string, cleared: number): string {
	return cleared > 0
		? `${name} can sign in again: their wrong codes were cleared.`
		: `${name} had no wrong codes to clear.`;
}
