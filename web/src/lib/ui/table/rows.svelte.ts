/**
 * The rows of a table, read a page at a time as the person scrolls.
 *
 * - One query (the address's sort, filters and search) at a time. A new query reads page 1 (the
 *   old rows stay, `ready` false, until it answers); an answer to an older query never replaces the newer one (every answer carries
 *   the number of the query it was asked for).
 * - `total` and `matching` come with the first page of a query only (later pages answer null):
 *   the first page's numbers are kept until the query changes or `refresh()` reads them again.
 * - A page that fails keeps what is shown and offers "Try again" (`retry()`); a first page that
 *   fails leaves nothing from the old query on screen.
 * - A cursor the server no longer accepts (400 `invalid_request`) drops the cursor and starts over.
 * - `refresh()` reads again as many pages as are on screen (a live update) and swaps them in only
 *   if the query did not change meanwhile.
 * - `patch(id, fields)` shows a saved cell at once.
 */
import { untrack } from 'svelte';

export interface Page<T> {
	items: T[];
	next_cursor: string | null;
	total?: number | null;
	matching?: number | null;
}

/** `query` is the query string without a leading `?` and without cursor or limit. */
export type FetchPage<T> = (query: string, cursor: string | null) => Promise<Page<T>>;

export const PAGE_SIZE = 100;
export const NETWORK_SENTENCE = 'We could not reach the server. Check your connection and try again.';

/** The sentence for a failure: the server's own when it sent one. */
export function sentenceOf(e: unknown): string {
	if (e && typeof e === 'object' && 'message' in e && typeof (e as { message: unknown }).message === 'string' && (e as { message: string }).message) {
		return (e as { message: string }).message;
	}
	return NETWORK_SENTENCE;
}

const isStaleCursor = (e: unknown): boolean =>
	!!e && typeof e === 'object' && ((e as { code?: string }).code === 'invalid_request' || (e as { status?: number }).status === 400);

export class Rows<T extends { id: string }> {
	items = $state<T[]>([]);
	/** Rows the person may see, unfiltered. null until the first page answers. */
	total = $state<number | null>(null);
	/** Rows after search and filters. */
	matching = $state<number | null>(null);
	/** A page is being read. */
	loading = $state(false);
	/** The first page of the current query has answered. */
	ready = $state(false);
	error = $state<string | null>(null);
	nextCursor = $state<string | null>(null);

	query = $state('');
	private gen = 0;
	private pages = 0;
	private refreshing = false;
	private pins = new Map<string, Partial<T>>();
	private fetchPage: FetchPage<T>;

	constructor(fetchPage: FetchPage<T>) {
		this.fetchPage = fetchPage;
	}

	/** More rows can be read. */
	get hasMore(): boolean {
		return this.nextCursor !== null;
	}

	/** Start a query: clears the rows and reads its first page. Same query again: does nothing unless `force`. */
	reset(query: string, force = false): Promise<void> {
		// Called from an `$effect` that watches the query: reading and writing the store's own
		// state here must not make that effect depend on it.
		return untrack(() => this.start(query, force));
	}

	private start(query: string, force: boolean): Promise<void> {
		if (!force && query === this.query && (this.ready || this.loading)) return Promise.resolve();
		this.query = query;
		this.gen++;
		// The rows of the old query stay on screen, dimmed, until the first page of the new one
		// answers (focus and scroll survive a sort or a filter); `ready` is false meanwhile.
		this.nextCursor = null;
		this.ready = false;
		this.error = null;
		this.pages = 0;
		return this.read(null, this.gen);
	}

	/** The next page, when there is one and none is being read. */
	loadMore(): Promise<void> {
		if (!this.ready || this.loading || this.refreshing || this.nextCursor === null || this.error) return Promise.resolve();
		return this.read(this.nextCursor, this.gen);
	}

	/** "Try again" after a failure: the failed page again. */
	retry(): Promise<void> {
		if (this.loading) return Promise.resolve();
		this.error = null;
		if (!this.ready) return this.read(null, this.gen);
		return this.nextCursor === null ? Promise.resolve() : this.read(this.nextCursor, this.gen);
	}

	private async read(cursor: string | null, gen: number): Promise<void> {
		this.loading = true;
		this.error = null;
		try {
			const page = await this.fetchPage(this.query, cursor);
			if (gen !== this.gen) return;
			if (cursor === null) {
				this.items = dedupe([], page.items);
				this.total = page.total ?? null;
				this.matching = page.matching ?? null;
				this.ready = true;
				this.pages = 1;
			} else {
				this.items = dedupe(this.items, page.items);
				this.pages++;
			}
			this.nextCursor = page.next_cursor;
		} catch (e) {
			if (gen !== this.gen) return;
			if (cursor !== null && isStaleCursor(e)) {
				this.loading = false;
				await this.reset(this.query, true);
				return;
			}
			this.error = sentenceOf(e);
			if (cursor === null) {
				this.items = [];
				this.ready = false;
			}
		} finally {
			if (gen === this.gen) this.loading = false;
		}
	}

	/** Read again the pages that are on screen, and swap them in if nothing changed meanwhile. */
	async refresh(): Promise<void> {
		if (!this.ready || this.refreshing) return;
		const gen = this.gen;
		const want = this.pages;
		this.refreshing = true;
		try {
			let items: T[] = [];
			let cursor: string | null = null;
			let next: string | null = null;
			let total: number | null = null;
			let matching: number | null = null;
			for (let i = 0; i < want; i++) {
				const page: Page<T> = await this.fetchPage(this.query, cursor);
				if (gen !== this.gen) return;
				if (i === 0) {
					total = page.total ?? null;
					matching = page.matching ?? null;
				}
				items = dedupe(items, page.items);
				next = page.next_cursor;
				if (next === null) break;
				cursor = next;
			}
			if (gen !== this.gen) return;
			// A cell saved while this was being read keeps its optimistic value until its save ends.
			for (const r of items) {
				const pin = this.pins.get(r.id);
				if (pin) Object.assign(r, pin);
			}
			this.items = items;
			this.nextCursor = next;
			if (total !== null) this.total = total;
			if (matching !== null) this.matching = matching;
		} catch {
			// A refresh that fails leaves the screen as it is; the next live update tries again.
		} finally {
			this.refreshing = false;
		}
	}

	/** A saved cell: change the row at once. */
	patch(id: string, fields: Partial<T>): void {
		const row = this.items.find((r) => r.id === id);
		if (row) Object.assign(row, fields);
	}

	/** Hold a cell's optimistic value across a `refresh()` that was already in flight. */
	pin(id: string, fields: Partial<T>): void {
		this.pins.set(id, { ...this.pins.get(id), ...fields });
	}

	unpin(id: string): void {
		this.pins.delete(id);
	}

	get(id: string): T | undefined {
		return this.items.find((r) => r.id === id);
	}

	/** Take rows out (a row that left the list: parked, deleted). `matching` follows. */
	remove(ids: string[]): void {
		const gone = new Set(ids);
		const before = this.items.length;
		this.items = this.items.filter((r) => !gone.has(r.id));
		const n = before - this.items.length;
		if (n && this.matching !== null) this.matching = Math.max(0, this.matching - n);
		if (n && this.total !== null) this.total = Math.max(0, this.total - n);
	}
}

/** Rows appended, a row already shown (one that moved between pages) kept once. */
export function dedupe<T extends { id: string }>(have: T[], more: T[]): T[] {
	const seen = new Set(have.map((r) => r.id));
	const out = have.slice();
	for (const r of more) if (!seen.has(r.id)) (seen.add(r.id), out.push(r));
	return out;
}

/** "4,712" with commas. */
export const formatCount = (n: number): string => n.toLocaleString('en-GB');

/**
 * The words for how many rows there are, for beside a page's title and for the filter bar:
 * "4,712 people", "312 of 4,712 people" (a filter or search leaves some out), "1 company".
 * `total` and `matching` come with the first page. An older server sends neither: then the number
 * of rows loaded counts only when the list is complete (no next cursor); otherwise '' (nothing is
 * better than a wrong number).
 */
export function countWords(
	c: { total: number | null; matching: number | null; loaded: number; complete: boolean; filtered?: boolean },
	noun: string,
	singular = noun
): string {
	const word = (n: number) => `${formatCount(n)} ${n === 1 ? singular : noun}`;
	const { total, matching } = c;
	if (matching !== null && total !== null) return matching === total && !c.filtered ? word(total) : `${formatCount(matching)} of ${word(total)}`;
	if (matching !== null) return word(matching);
	if (total !== null) return word(total);
	return c.complete ? word(c.loaded) : '';
}

/** `countWords` for a `Rows` store: `countText(rows, 'people', 'person', filtered)`: `filtered` is true when a filter or a search is on, so 20 of 20 reads "20 of 20 people". */
export function countText<T extends { id: string }>(rows: Rows<T>, noun: string, singular = noun, filtered = false): string {
	return countWords({ total: rows.total, matching: rows.matching, loaded: rows.items.length, complete: rows.ready && !rows.hasMore && !rows.error, filtered }, noun, singular);
}
