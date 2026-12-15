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
	{ slug: 'team', label: 'Team', allowed: () => true },
	{ slug: 'calling', label: 'Calling', allowed: (me) => !!me.sales_caps?.includes('sales.calling_admin') },
	{ slug: 'whatsapp', label: 'WhatsApp', allowed: () => true },
	{ slug: 'email', label: 'Email templates', allowed: () => true },
	{ slug: 'board', label: 'Team board', allowed: () => true },
	{ slug: 'reasons', label: 'Reasons and waiting for', allowed: () => true }
];

/** The pages whose changes are saved as they are made (no Save bar): the layout says so once, under the title. */
export const SAVES_AT_ONCE: ReadonlySet<string> = new Set(['statuses', 'team', 'whatsapp']);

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
