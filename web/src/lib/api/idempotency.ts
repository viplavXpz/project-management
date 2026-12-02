/**
 * One `Idempotency-Key` per click (RACE-6). `mutator.run` (ui/mutate.svelte.ts) makes a fresh key
 * for each change and starts the request inside `withIdempotencyKey`; `api()` takes the key for
 * the first POST that request sends. The API honours it on the create endpoints (comments,
 * logged comments, versions, milestones, tasks, delay flags) and answers a repeat of the same key
 * with the first answer instead of a second row, so a retry or a double click cannot create twice.
 * Any other POST carries the header too and the API ignores it there.
 *
 * Kept free of `$app/*` so it runs in the unit tests.
 */

let pending: string | null = null;

/** A fresh random key: 8 to 100 characters of letters, digits and dashes, as the API requires. */
export function newIdempotencyKey(): string {
	const c = (globalThis as { crypto?: { randomUUID?: () => string } }).crypto;
	if (c?.randomUUID) return c.randomUUID();
	const bytes = Array.from({ length: 4 }, () => Math.floor(Math.random() * 0x100000000).toString(16));
	return `k-${Date.now().toString(36)}-${bytes.join('')}`;
}

/** Run `start` (which begins a request synchronously) so that its first POST carries `key`. */
export function withIdempotencyKey<T>(key: string, start: () => T): T {
	pending = key;
	try {
		return start();
	} finally {
		pending = null;
	}
}

/** The key waiting for a POST, taken once (a second POST of the same click gets none). */
export function takeIdempotencyKey(method: string | undefined): string | null {
	if ((method ?? 'GET').toUpperCase() !== 'POST' || pending === null) return null;
	const key = pending;
	pending = null;
	return key;
}
