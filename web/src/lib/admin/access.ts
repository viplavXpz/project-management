/** Which admin screens a person may open (the API enforces the same rules). */
export interface AdminAccess {
	people: boolean;
	roles: boolean;
	clients: boolean;
	calendar: boolean;
	/** Background jobs (dead and failed media processing, with Replay). */
	jobs: boolean;
	/** The audit log (Plan 8). */
	audit: boolean;
}

export function adminAccess(studioCaps: string[]): AdminAccess {
	return {
		people: studioCaps.includes('users.manage'),
		roles: studioCaps.includes('roles.manage'),
		// Client companies are created with projects, so whoever may create projects manages them.
		clients: studioCaps.includes('project.create'),
		calendar: studioCaps.includes('settings.manage'),
		jobs: studioCaps.includes('settings.manage'),
		audit: studioCaps.includes('audit.view')
	};
}

/** The first admin screen this person may open, or null for none. */
export function firstAdminPage(a: AdminAccess): string | null {
	if (a.people) return '/admin/people';
	if (a.roles) return '/admin/roles';
	if (a.clients) return '/admin/clients';
	if (a.calendar) return '/admin/calendar';
	if (a.jobs) return '/admin/jobs';
	if (a.audit) return '/admin/audit';
	return null;
}
