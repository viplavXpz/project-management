/**
 * The sales pages a person may open (contract C6); the sidebar's Sales groups are drawn from it
 * (`shell/items.ts`).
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
	{ label: 'Leads', path: '/sales/people', cap: 'sales.use' },
	{ label: 'Companies', path: '/sales/companies', cap: 'sales.use' },
	// The board API needs `sales.see_all`; Numbers is for everyone (a rep sees their own).
	{ label: 'Team board', path: '/sales/team', cap: 'sales.see_all' },
	{ label: 'Numbers', path: '/sales/numbers', cap: 'sales.use' },
	{ label: 'Sent emails', path: '/sales/emails', cap: 'sales.see_all' },
	{ label: 'Imports', path: '/sales/imports', cap: 'sales.import' },
	{ label: 'Parked', path: '/sales/parked', cap: 'sales.assign' },
	{ label: 'Settings', path: '/settings/sales', cap: 'sales.settings' }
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

/** Whether Numbers shows the whole team (and its cuts), as the API decides: `sales.numbers` or
 *  `sales.see_all`. Anyone else sees their own numbers by week. */
export function seesTeamNumbers(me: Me): boolean {
	const caps = me.sales_caps ?? [];
	return caps.includes('sales.numbers') || caps.includes('sales.see_all');
}
