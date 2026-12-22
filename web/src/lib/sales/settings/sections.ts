/**
 * The sections of Sales settings (Part 4): one page each at `/settings/sales/<slug>` (the old
 * `/sales/settings/<slug>` redirects there), in the order of Settings' Sales group. Pure, so the unit tests run it; the layout draws it.
 */
export interface SettingsSection {
	slug: string;
	label: string;
}

type Me = { sales_caps?: string[]; studio_caps?: string[]; preview_of?: unknown };

const ALL: (SettingsSection & { allowed: (me: Me) => boolean })[] = [
	{ slug: 'statuses', label: 'Statuses', allowed: () => true },
	{ slug: 'day', label: 'The day', allowed: () => true },
	// Who is in sales and which Admins take leads; roles are changed in Settings > People.
	{ slug: 'team', label: 'Sales team', allowed: () => true },
	{ slug: 'calling', label: 'Calling', allowed: (me) => !!me.sales_caps?.includes('sales.calling_admin') },
	{ slug: 'whatsapp', label: 'WhatsApp', allowed: () => true },
	{ slug: 'email', label: 'Email templates', allowed: () => true },
	// When a lead is reminded of a meeting, and how (22 Dec).
	{ slug: 'reminders', label: 'Meeting reminders', allowed: () => true },
	// The Team page's flag and warning rules (was "Team board", UX review 7.7).
	{ slug: 'board', label: 'Flags and warnings', allowed: () => true },
	// What a next action can wait for. The reasons for closing are the closed statuses now (D3).
	{ slug: 'reasons', label: 'Waiting for', allowed: () => true }
];

/**
 * How a Settings page saves (ruling 1.2, 16 Dec): a page is a list page or a form page, never
 * both. On a list page every change saves at once (a row switch, add / remove / reorder, a
 * row's Edit dialog or panel on its Save) and a toast says so, with Undo where the change can
 * simply be reversed. On a form page nothing saves until the Save bar at the foot, switches
 * included. No page needs a sentence to say which it is.
 */
export const SAVE_MODEL: Readonly<Record<string, 'list' | 'form'>> = {
	statuses: 'list',
	day: 'form',
	team: 'list',
	calling: 'list',
	whatsapp: 'list',
	email: 'list',
	reminders: 'form',
	board: 'form',
	reasons: 'list'
};

/** The sections this person may open, in menu order; none without `sales.settings`. */
export function settingsSections(me: Me): SettingsSection[] {
	if (!me.sales_caps?.includes('sales.settings')) return [];
	return ALL.filter((s) => s.allowed(me)).map(({ slug, label }) => ({ slug, label }));
}

/** `/settings/sales` opens this one. */
export function defaultSection(me: Me): SettingsSection | null {
	return settingsSections(me)[0] ?? null;
}

export function findSection(me: Me, slug: string): SettingsSection | null {
	return settingsSections(me).find((s) => s.slug === slug) ?? null;
}
