/**
 * The menu's rules (redesign spec, Part 1): the sidebar's items, the Settings menu, the phone bar,
 * the brand, the way back from Settings and the old settings addresses. Pure, so the unit tests
 * run it; the shell draws it. Who sees what is decided by today's rules (`landing`, `usesSales`,
 * `salesLinks`, `seesTeamNumbers`, `adminAccess`, `settingsSections`), called here, never copied.
 */
import { adminAccess } from '$lib/admin/access';
import { landing, usesSales, type Me } from '$lib/nav';
import { inCallingLayout } from '$lib/sales/day/calling-queue';
import { salesLinks, seesTeamNumbers } from '$lib/sales/nav';
import { settingsSections } from '$lib/sales/settings/sections';
import { mayOpenSetup } from '$lib/setup/setup';

export type { Me };

/**
 * THE RULE FOR MARKS IN THE MENU (ruling 9; the sidebar, the phone's bar and the More sheet all
 * draw from this one rule):
 *  - A plain number means "waiting for you": things to do now (Home's things that need you, My
 *    work's open items, Parked leads, a problem on Health, Today's follow-ups that are due).
 *  - The orange dot beside a number means "a reply is waiting" (the Inbox) and nothing else.
 *  - Progress is not a mark: Today's "0/50" is not in the menu; the Today page shows it.
 *  - The white dot on More only says that something inside More has a number; the item that
 *    carries it shows it.
 * A mark never appears for a number that is zero or unknown.
 */
/** Which of the `/api/me/nav-counts` numbers an item shows. */
/** `problems` is the Admin's system problems (Health), the same mark the foot's Settings carries. */
export type CountKey = 'home' | 'my_work' | 'today' | 'inbox' | 'parked' | 'notifications' | 'problems';

export interface NavItem {
	/** Stable within one menu (main or Settings). */
	id: string;
	label: string;
	href: string;
	/** An icon name for the shell to draw (`web/src/lib/ui/icons.ts`). */
	icon: string;
	/** The open page's item: at most one per menu. */
	current: boolean;
	count?: CountKey;
}

export interface NavGroup {
	/** Empty when the person has only one group. */
	heading: string;
	items: NavItem[];
	/** Which half of the product the group is in: the menu draws a stronger line where studio
	 *  work ends and sales starts (review 5.6). */
	area?: 'studio' | 'sales';
}

type Draft = Omit<NavItem, 'current'>;
type DraftGroup = { heading: string; items: Draft[]; area?: 'studio' | 'sales' };

/** The path without its query or fragment. */
function pathOf(address: string): string {
	return address.split(/[?#]/, 1)[0];
}

/** Whether `path` is the item's page or below it. Home (`/`) is only `/` itself. */
function under(path: string, href: string): boolean {
	if (href === '/') return path === '/';
	return path === href || path.startsWith(`${href}/`);
}

/** Drops empty groups, keeps headings only when there is more than one, and marks the one open
 *  item: the longest href the path is at or under. */
function finish(groups: DraftGroup[], address: string): NavGroup[] {
	const path = pathOf(address);
	const kept = groups.filter((g) => g.items.length > 0);
	let open: Draft | null = null;
	for (const item of kept.flatMap((g) => g.items)) {
		if (under(path, item.href) && (!open || item.href.length > open.href.length)) open = item;
	}
	return kept.map((g) => ({
		heading: kept.length > 1 ? g.heading : '',
		items: g.items.map((item) => ({ ...item, current: item === open })),
		...(g.area ? { area: g.area } : {})
	}));
}

/**
 * The sidebar's groups (spec Part 1, the sidebar table): Studio, Sales, Sales team. A client has
 * none. My work (R26): for anyone who lands on it; on Home, with `work.status_own`, work assigned
 * now (`hasWork`), or while on My work.
 */
export function mainGroups(me: Me, path: string, hasWork: boolean): NavGroup[] {
	const land = landing(me);
	if (land === 'client') return [];
	const onMyWork = under(pathOf(path), '/my-work');
	const myWork: Draft = { id: 'my-work', label: 'My work', href: '/my-work', icon: 'checklist', count: 'my_work' };
	const projects: Draft = { id: 'projects', label: 'Projects', href: '/projects', icon: 'folder' };
	const studio: Draft[] = [];
	if (land === 'home') {
		studio.push({ id: 'home', label: 'Home', href: '/', icon: 'home', count: 'home' }, projects);
		if (me.studio_caps.includes('schedule.view_all')) {
			studio.push({ id: 'schedule', label: 'Schedule', href: '/schedule', icon: 'calendar' });
		}
		if (hasWork || me.studio_caps.includes('work.status_own') || onMyWork) studio.push(myWork);
	} else if (land === 'work') {
		studio.push(myWork, projects);
	}

	// The sales tabs this person may open today; none without `sales.use` on the studio side.
	const tabs = new Set(usesSales(me) ? salesLinks(me, path).map((t) => t.href) : []);
	const team = seesTeamNumbers(me);
	const sales: Draft[] = [];
	const salesTeam: Draft[] = [];
	if (tabs.has('/sales/today')) sales.push({ id: 'today', label: 'Today', href: '/sales/today', icon: 'phone-call', count: 'today' });
	if (tabs.has('/sales/inbox')) sales.push({ id: 'inbox', label: 'Inbox', href: '/sales/inbox', icon: 'inbox', count: 'inbox' });
	if (tabs.has('/sales/people')) sales.push({ id: 'people', label: 'Leads', href: '/sales/people', icon: 'users' });
	if (tabs.has('/sales/companies')) sales.push({ id: 'companies', label: 'Companies', href: '/sales/companies', icon: 'building' });
	if (tabs.has('/sales/numbers') && !team) {
		sales.push({ id: 'my-numbers', label: 'My numbers', href: '/sales/numbers', icon: 'chart-bar' });
	}
	if (tabs.has('/sales/team')) salesTeam.push({ id: 'team', label: 'Team board', href: '/sales/team', icon: 'users-group' });
	if (tabs.has('/sales/numbers') && team) {
		salesTeam.push({ id: 'numbers', label: 'Numbers', href: '/sales/numbers', icon: 'chart-bar' });
	}
	if (tabs.has('/sales/emails')) salesTeam.push({ id: 'sent-emails', label: 'Sent emails', href: '/sales/emails', icon: 'mail' });
	if (tabs.has('/sales/imports')) salesTeam.push({ id: 'imports', label: 'Imports', href: '/sales/imports', icon: 'upload' });
	if (tabs.has('/sales/parked')) {
		salesTeam.push({ id: 'parked', label: 'Parked', href: '/sales/parked', icon: 'player-pause', count: 'parked' });
	}

	return finish(
		[
			{ heading: 'Studio', items: studio, area: 'studio' },
			// Review 5.6: "My calls" (the person's own selling) and "Sales team" (running the team),
			// not "Sales" and "Sales team", which read as the same thing.
			{ heading: 'My calls', items: sales, area: 'sales' },
			{ heading: 'Sales team', items: salesTeam, area: 'sales' }
		],
		path
	);
}

/** Menu labels that differ from a section's name: short, so the Settings menu fits a laptop
 *  (review 3.2). */
const MENU_LABEL: Record<string, string> = {};

/** Icons of the Sales settings sections, by slug. */
const SECTION_ICON: Record<string, string> = {
	statuses: 'list',
	day: 'sun',
	team: 'users-group',
	calling: 'phone',
	whatsapp: 'message',
	email: 'template',
	reminders: 'calendar',
	board: 'layout-board',
	reasons: 'flag'
};

/**
 * The Settings menu (spec Part 1, "Settings at its own addresses"): You, Studio, System, Sales,
 * each page by today's rights. Everyone, a client too (R14), has Notification settings (the bell's list is "Notifications": ruling 7).
 */
export function settingsGroups(me: Me, path: string): NavGroup[] {
	const a = adminAccess(me.studio_caps);

	const you: Draft[] = [{ id: 'notifications', label: 'Notification settings', href: '/settings/notifications', icon: 'sliders' }];
	if (usesSales(me)) you.push({ id: 'email', label: 'Email and calendar', href: '/settings/email', icon: 'mail' });

	const studio: Draft[] = [];
	if (a.people) studio.push({ id: 'people', label: 'Staff', href: '/settings/people', icon: 'users' });
	if (a.roles) studio.push({ id: 'roles', label: 'Roles', href: '/settings/roles', icon: 'shield' });
	// A preview is read-only and Clients is read by project.create (a changing right), so in a
	// preview its page would only say Not found.
	if (a.clients && !me.preview_of) studio.push({ id: 'clients', label: 'Client companies', href: '/settings/clients', icon: 'building' });
	// Short in the menu (review 3.2); the page says "Working days and holidays".
	if (a.calendar) studio.push({ id: 'calendar', label: 'Holidays', href: '/settings/calendar', icon: 'calendar' });

	// Today's /sales/settings pages sit in the sales area (Not found without `sales.use`) and their
	// APIs need a sales user, so the sections need `sales.use` as well as `sales.settings`.
	const sales: Draft[] = (usesSales(me) ? settingsSections(me) : []).map((s) => ({
		id: `sales-${s.slug}`,
		// The menu says what the page is called.
		label: MENU_LABEL[s.slug] ?? s.label,
		href: `/settings/sales/${s.slug}`,
		icon: SECTION_ICON[s.slug] ?? 'settings'
	}));

	const system: Draft[] = [];
	if (a.health) system.push({ id: 'health', label: 'Health', href: '/settings/health', icon: 'heart-rate', count: 'problems' });
	// The AI helper block on Health is for `settings.manage` (GET|PUT /api/assistant/settings).
	if (a.system) system.push({ id: 'ai-helper', label: 'AI helper', href: '/settings/ai-helper', icon: 'sparkles' });
	if (a.audit) system.push({ id: 'audit', label: 'Audit', href: '/settings/audit', icon: 'history' });
	// R24: the setup checklist's page.
	if (mayOpenSetup(me)) {
		system.push({ id: 'setup', label: 'Setup', href: '/settings/setup', icon: 'list-check' });
	}

	return finish(
		[
			{ heading: 'You', items: you },
			{ heading: 'Studio', items: studio },
			// System before Sales (review 3.2): an Admin's Health and Audit are never under the fold.
			{ heading: 'System', items: system },
			{ heading: 'Sales', items: sales }
		],
		path
	);
}

/** Whether the person may open this settings address: its path is one of their own Settings
 *  menu's pages (the one menu rule; the setup checklist links only to those, I1). */
export function settingsPlace(me: Me): (href: string) => boolean {
	const places = new Set(settingsGroups(me, '/settings').flatMap((g) => g.items.map((i) => pathOf(i.href))));
	return (href) => places.has(pathOf(href));
}

/** The address the main menu marks its open item by: a lead in the calling layout (opened from
 *  Today, `?queue=today`) is under Today (R45); a company page (`/companies/{id}`) is under
 *  Companies; anything else is its own path. */
export function menuPath(url: { pathname: string; searchParams: { get(name: string): string | null } }): string {
	if (inCallingLayout(url)) return '/sales/today';
	return under(url.pathname, '/companies') ? '/sales/companies' : url.pathname;
}

/** Whether the address is in Settings (`/settings` and below). */
export function inSettings(path: string): boolean {
	return under(pathOf(path), '/settings');
}

/** The phone's bottom bar: the person's first three items (R22); More holds the rest. Someone
 *  who takes leads always has Today there, in the third place when the studio's items come first
 *  (review 5.6: an Admin who sells had Today two taps away). */
export function barItems(groups: NavGroup[]): NavItem[] {
	const all = groups.flatMap((g) => g.items);
	const first = all.slice(0, 3);
	const today = all.find((i) => i.id === 'today' && i.href === '/sales/today');
	if (!today || first.includes(today) || first.length < 3) return first;
	return [...first.slice(0, 2), today];
}

/** "Xperienz Sales" for someone whose items are all sales items, else "Xperienz". */
export function brandName(groups: NavGroup[]): 'Xperienz' | 'Xperienz Sales' {
	const items = groups.flatMap((g) => g.items);
	return items.length > 0 && items.every((i) => under(i.href, '/sales')) ? 'Xperienz Sales' : 'Xperienz';
}

/** The landing page's address. */
function landingAddress(me: Me): string {
	switch (landing(me)) {
		case 'work':
			return '/my-work';
		case 'sales':
			return '/sales/today';
		default:
			return '/';
	}
}

/** The person's own place, for a back link ("Back to Home"): Home, or My work for someone with no
 *  Home, or Today for someone in sales only. */
export function ownPlace(me: Me): { label: string; href: string } {
	switch (landing(me)) {
		case 'work':
			return { label: 'My work', href: '/my-work' };
		case 'sales':
			return { label: 'Today', href: '/sales/today' };
		default:
			return { label: 'Home', href: '/' };
	}
}

/** "Back to app": the last page outside Settings, else the landing page. An old settings address
 *  leads back into Settings, so it does not count as outside. */
export function backFromSettings(lastOutside: string | null, me: Me): string {
	if (lastOutside && !inSettings(lastOutside) && oldSettingsAddress(pathOf(lastOutside)) === null) return lastOutside;
	return landingAddress(me);
}

/** Old settings addresses and their new ones; each covers its sub-paths. Health was one page with
 *  its parts at their own addresses (R3). */
const OLD: [string, string][] = [
	['/admin/people', '/settings/people'],
	['/admin/roles', '/settings/roles'],
	['/admin/clients', '/settings/clients'],
	['/admin/calendar', '/settings/calendar'],
	['/admin/health', '/settings/health'],
	['/admin/jobs', '/settings/health/jobs'],
	['/admin/notifications', '/settings/health/notifications'],
	['/admin/system', '/settings/health/system'],
	['/admin/audit', '/settings/audit'],
	['/sales/settings', '/settings/sales']
];

/** The new address of an old settings page, with its sub-path; null for any other path. Query
 *  strings are the redirect route's to carry. */
export function oldSettingsAddress(path: string): string | null {
	if (path === '/admin') return '/settings';
	for (const [from, to] of OLD) {
		if (under(path, from)) return to + path.slice(from.length);
	}
	return null;
}
