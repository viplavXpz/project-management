/**
 * The sections of Sales settings (Part 4): one page each at `/sales/settings/<slug>`, in the
 * order of the menu. Pure, so the unit tests run it; the layout draws it.
 */
export interface SettingsSection {
	slug: string;
	label: string;
}

type Me = { sales_caps?: string[]; studio_caps?: string[]; preview_of?: unknown };

const ALL: (SettingsSection & { allowed: (me: Me) => boolean })[] = [
	{ slug: 'statuses', label: 'Statuses', allowed: () => true },
	{ slug: 'day', label: 'The day', allowed: () => true },
	// Who takes leads: an Admin's choice (roles themselves are changed in Admin > People).
	{ slug: 'team', label: 'Team', allowed: (me) => !!me.studio_caps?.includes('users.manage') && !me.preview_of },
	{ slug: 'calling', label: 'Calling', allowed: (me) => !!me.sales_caps?.includes('sales.calling_admin') },
	{ slug: 'whatsapp', label: 'WhatsApp', allowed: () => true },
	{ slug: 'email', label: 'Email and meetings', allowed: () => true },
	{ slug: 'board', label: 'Team board', allowed: () => true },
	{ slug: 'reasons', label: 'Reasons', allowed: () => true }
];

/** The sections this person may open, in menu order; none without `sales.settings`. */
export function settingsSections(me: Me): SettingsSection[] {
	if (!me.sales_caps?.includes('sales.settings')) return [];
	return ALL.filter((s) => s.allowed(me)).map(({ slug, label }) => ({ slug, label }));
}

/** `/sales/settings` opens this one. */
export function defaultSection(me: Me): SettingsSection | null {
	return settingsSections(me)[0] ?? null;
}

export function findSection(me: Me, slug: string): SettingsSection | null {
	return settingsSections(me).find((s) => s.slug === slug) ?? null;
}
