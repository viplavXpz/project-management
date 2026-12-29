/** The "Sent emails" page's address and words. Pure, so it is tested without a page. */

const KEYS = ['rep_id', 'from', 'to', 'market', 'replied', 'page'] as const;

/** The API's query from the page's address: only the words it knows, with a value. */
export function sentQuery(params: URLSearchParams): string {
	const q = new URLSearchParams();
	for (const k of KEYS) {
		const v = params.get(k);
		if (v) q.set(k, v);
	}
	return q.toString();
}

/** The address with these filters changed (an empty one is taken out), back on the first page
 *  unless the page itself is what changes. */
export function withFilters(search: string, change: Record<string, string>): string {
	const q = new URLSearchParams(search);
	if (!('page' in change)) q.delete('page');
	for (const [k, v] of Object.entries(change)) {
		if (v) q.set(k, v);
		else q.delete(k);
	}
	return `?${q}`;
}

/** "1 email", "120 emails"; "51 to 100 of 120 emails" when there are more pages. */
export function countLine(total: number, page: number, size: number, shown: number): string {
	const word = total === 1 ? 'email' : 'emails';
	if (total <= size) return `${total} ${word}`;
	const first = (page - 1) * size + 1;
	return `${first} to ${first + shown - 1} of ${total} ${word}`;
}
