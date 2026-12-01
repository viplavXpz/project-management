/** The full history page (Plan 6 D14): paging and the deep link `#entry-{id}`. */

/** The API's page size (`GET …/history`): a shorter page is the last one (gate C-8). */
export const HISTORY_PAGE = 200;
/** A deep link gives up after this many pages in all. */
export const MAX_SEARCH_PAGES = 10;

/** More entries may follow a page of this length. */
export function hasMore(pageLength: number): boolean {
	return pageLength >= HISTORY_PAGE;
}

/** The entry a hash points at (`#entry-{id}`), or null. */
export function entryIdOf(hash: string): string | null {
	const m = /^#entry-([0-9a-fA-F-]{8,64})$/.exec(hash);
	return m ? m[1] : null;
}
