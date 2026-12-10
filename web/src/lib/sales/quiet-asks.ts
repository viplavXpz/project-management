/**
 * Questions the sales pages ask the server that it may answer "not now" or "off" (a top-up
 * asked less than ten minutes ago: 429; calling not set up for this rep: 404). Every page change
 * would ask again and get the same answer, so a tab remembers when it last asked
 * (`sessionStorage`, per tab) and does not ask again for a while.
 */

export interface KeyValueStore {
	getItem(key: string): string | null;
	setItem(key: string, value: string): void;
}

/** True when `key` was marked less than `windowMs` ago. */
export function askedRecently(store: KeyValueStore | null, key: string, now: number, windowMs: number): boolean {
	try {
		const at = Number(store?.getItem(key));
		return Number.isFinite(at) && at > 0 && at <= now && now - at < windowMs;
	} catch {
		return false;
	}
}

export function markAsked(store: KeyValueStore | null, key: string, now: number): void {
	try {
		store?.setItem(key, String(now));
	} catch {
		// Private mode or a full store: the question is asked again, which is only slower.
	}
}

/** This tab's store, or null on the server. */
export function tabStore(): KeyValueStore | null {
	return typeof sessionStorage === 'undefined' ? null : sessionStorage;
}
