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
