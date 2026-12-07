/** Which admin screens a person may open (the API enforces the same rules). */
export interface AdminAccess {
	people: boolean;
	roles: boolean;
	clients: boolean;
	calendar: boolean;
	/** Health: the watchdog's checks, disks, backups, background jobs (`settings.manage`). */
	system: boolean;
	/** Health, the messages part: delivery status and people who cannot be reached
	 *  (`settings.manage` or `users.manage`). */
	messages: boolean;
	/** Health at all (Admins; the redesign keeps Leads out of it). */
	health: boolean;
	/** The audit log (Plan 8). */
	audit: boolean;
}

export function adminAccess(studioCaps: string[]): AdminAccess {
	const system = studioCaps.includes('settings.manage');
	const messages = system || studioCaps.includes('users.manage');
	return {
		people: studioCaps.includes('users.manage'),
		roles: studioCaps.includes('roles.manage'),
		// Client companies are created with projects, so whoever may create projects manages them.
		clients: studioCaps.includes('project.create'),
		calendar: studioCaps.includes('settings.manage'),
		system,
		messages,
		health: messages,
		audit: studioCaps.includes('audit.view')
	};
}

/** The first admin screen this person may open, or null for none. */
export function firstAdminPage(a: AdminAccess): string | null {
	if (a.people) return '/admin/people';
	if (a.roles) return '/admin/roles';
	if (a.clients) return '/admin/clients';
	if (a.calendar) return '/admin/calendar';
	if (a.health) return '/admin/health';
	if (a.audit) return '/admin/audit';
	return null;
}

/** One tab of the admin strip. */
export interface AdminTab {
	label: string;
	href: string;
	/** Paths (and their children) that make this tab the current one. */
	under: string[];
}

/** The admin strip (redesign spec 4): People, Roles, Clients, Calendar, Health, Audit. */
export function adminTabs(a: AdminAccess): AdminTab[] {
	const tabs: AdminTab[] = [];
	if (a.people) tabs.push({ label: 'People', href: '/admin/people', under: ['/admin/people'] });
	if (a.roles) tabs.push({ label: 'Roles', href: '/admin/roles', under: ['/admin/roles'] });
	if (a.clients) tabs.push({ label: 'Clients', href: '/admin/clients', under: ['/admin/clients'] });
	if (a.calendar) tabs.push({ label: 'Calendar', href: '/admin/calendar', under: ['/admin/calendar'] });
	if (a.health) tabs.push({ label: 'Health', href: '/admin/health', under: ['/admin/health'] });
	if (a.audit) tabs.push({ label: 'Audit', href: '/admin/audit', under: ['/admin/audit'] });
	return tabs;
}

export function tabIsCurrent(tab: AdminTab, path: string): boolean {
	return tab.under.some((p) => path === p || path.startsWith(`${p}/`));
}
