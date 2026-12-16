/**
 * The real address of a list page (review 5.1). A list writes its search, sort and filters into the
 * address with a shallow `replaceState`, so it can be sent and kept; SvelteKit's `page.url` stays the
 * address the page was opened at. Coming Back to the list, SvelteKit loads that first address
 * again, while the browser's address (and `page.shallow`) still holds the search. Read a list's
 * starting search here, never from `page.url`, so Back brings the search back.
 */
import { browser } from '$app/env';
import { page } from '$app/state';

/** The list's query string, with its `?` ('' when none). */
export function listSearch(): string {
	if (!browser) return page.url.search;
	if (location.pathname === page.url.pathname && location.search) return location.search;
	const shallow = page.shallow?.url;
	if (shallow && shallow.pathname === page.url.pathname) return shallow.search;
	return page.url.search;
}

/** The list's address, path and query (for "Back to app" and the like). */
export function listAddress(): string {
	return page.url.pathname + listSearch();
}
