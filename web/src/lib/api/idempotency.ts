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

// ---- Retry after a lost response (RACE-6) ----------------------------------------------------
//
// A write whose response never arrived may or may not have been committed. Sending the same
// request again with a new key could make it twice; with the same key the API answers with the
// first answer. So the last request that failed without any response is remembered (method,
// URL and body, with its key) and a repeat of exactly that request reuses the key. Any answer
// from the server, success or refusal, ends the memory. It also ends after a while: the API
// keeps keys only for a limited time.

const REMEMBER_MS = 10 * 60 * 1000;

let lost: { signature: string; key: string; at: number } | null = null;

/** What makes two requests "the same": method, URL and a text body. Null when it cannot be
 *  compared (a file, form data): such a request never reuses a key. */
export function requestSignature(method: string | undefined, url: string, body: unknown): string | null {
	if (body !== undefined && body !== null && typeof body !== 'string') return null;
	return JSON.stringify([(method ?? 'GET').toUpperCase(), url, body ?? null]);
}

/** The key to send: the remembered one when this is the same request that just failed, else
 *  `fresh`. */
export function keyForRequest(signature: string | null, fresh: string, now = Date.now()): string {
	if (signature !== null && lost && lost.signature === signature && now - lost.at <= REMEMBER_MS) {
		return lost.key;
	}
	return fresh;
}

/** Record how a keyed request ended: `answered` is whether any response came back. */
export function requestSettled(signature: string | null, key: string, answered: boolean, now = Date.now()): void {
	if (signature === null) return;
	if (answered) {
		if (lost?.signature === signature) lost = null;
		return;
	}
	lost = { signature, key, at: now };
}
