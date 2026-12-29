/** What the sales pills say (29 Dec: nothing floats over a working page). `NeedsEmailCard` and
 *  `WrapUpHost`, mounted once in the layout, write it; the Today header and the sidebar draw it.
 *  Written in the browser only, so the server's page is always empty. */
export const pills = $state({
	/** Leads that need an email, on a sales page; 0 elsewhere. */
	emails: 0,
	/** This is the Today page: its header has the pill, so the sidebar does not. */
	today: false,
	/** The list of them is open. */
	open: false,
	/** A call whose outcome is not saved yet, said by the sidebar; null where nothing says it. */
	unlogged: null as { href: string; name: string | null } | null
});
