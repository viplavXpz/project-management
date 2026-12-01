/** Which admin screens a person may open (the API enforces the same rules). */
export interface AdminAccess {
	people: boolean;
	roles: boolean;
	clients: boolean;
	calendar: boolean;
	/** Background jobs (dead and failed media processing, with Replay). */
	jobs: boolean;
	/** Notification status and unreachable people (Plan 7). */
	notifications: boolean;
	/** The audit log (Plan 8). */
	audit: boolean;
	/** System health: checks, disks, backups, alerts (Plan 8 H7). */
	system: boolean;
}

export function adminAccess(studioCaps: string[]): AdminAccess {
	return {
		people: studioCaps.includes('users.manage'),
		roles: studioCaps.includes('roles.manage'),
		// Client companies are created with projects, so whoever may create projects manages them.
		clients: studioCaps.includes('project.create'),
		calendar: studioCaps.includes('settings.manage'),
		jobs: studioCaps.includes('settings.manage'),
		notifications: studioCaps.includes('settings.manage') || studioCaps.includes('users.manage'),
		audit: studioCaps.includes('audit.view'),
		system: studioCaps.includes('settings.manage')
	};
}

/** The first admin screen this person may open, or null for none. */
export function firstAdminPage(a: AdminAccess): string | null {
	if (a.people) return '/admin/people';
	if (a.roles) return '/admin/roles';
	if (a.clients) return '/admin/clients';
	if (a.calendar) return '/admin/calendar';
	if (a.jobs) return '/admin/jobs';
	if (a.notifications) return '/admin/notifications';
	if (a.audit) return '/admin/audit';
	if (a.system) return '/admin/system';
	return null;
}
