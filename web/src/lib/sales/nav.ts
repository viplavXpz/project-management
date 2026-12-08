/**
 * The sales area's tabs (contract C6). Each tab is its own page, so they are links, styled as
 * tabs like the admin area's.
 */

export interface SalesLink {
	label: string;
	href: string;
	current: boolean;
}

type Me = { sales_caps?: string[] };

const TABS: { label: string; path: string; cap: string }[] = [
	{ label: 'Today', path: '/sales/today', cap: 'sales.use' },
	{ label: 'Inbox', path: '/sales/inbox', cap: 'sales.use' },
	{ label: 'People', path: '/sales/people', cap: 'sales.use' },
	{ label: 'Companies', path: '/sales/companies', cap: 'sales.use' },
	{ label: 'Team', path: '/sales/team', cap: 'sales.numbers' },
	{ label: 'Numbers', path: '/sales/numbers', cap: 'sales.numbers' },
	{ label: 'Imports', path: '/sales/imports', cap: 'sales.import' },
	{ label: 'Parked', path: '/sales/parked', cap: 'sales.assign' },
	{ label: 'Settings', path: '/sales/settings', cap: 'sales.settings' }
];

/** The tabs this person may open, in order; none without `sales.use`. */
export function salesLinks(me: Me, path: string): SalesLink[] {
	const caps = me.sales_caps ?? [];
	if (!caps.includes('sales.use')) return [];
	return TABS.filter((t) => caps.includes(t.cap)).map((t) => ({
		label: t.label,
		href: t.path,
		current: path === t.path || path.startsWith(`${t.path}/`)
	}));
}
