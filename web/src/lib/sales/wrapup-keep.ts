/**
 * A "Call from my phone" wrap-up kept in the browser (review P8). The server knows nothing about
 * such a call until it is wrapped up, so a reload, or a phone discarding the tab while the rep
 * talks, would lose it. It is kept per user, for a working day at most, and cleared on save.
 * Browser calls are not kept here: the server reopens those (`pending-wrap-up`).
 */
import type { PendingWrapUp } from './wrapup.svelte';

/** How long a kept wrap-up is brought back: 12 hours. */
export const KEEP_MS = 12 * 60 * 60 * 1000;

const keyOf = (userId: string) => `xp.sales.wrapup.${userId}`;

interface Kept {
	pending: PendingWrapUp;
	at: number;
}

/** Keep `pending` for `userId` (only a call from the rep's own phone). */
export function keep(storage: Storage, userId: string, pending: PendingWrapUp, now = Date.now()): void {
	if (pending.source !== 'phone') return;
	try {
		storage.setItem(keyOf(userId), JSON.stringify({ pending, at: now } satisfies Kept));
	} catch {
		// Storage full or switched off: the card still works for this page.
	}
}

export function dropKept(storage: Storage, userId: string): void {
	try {
		storage.removeItem(keyOf(userId));
	} catch {
		// Nothing to do.
	}
}

/** The kept wrap-up of `userId`, if any. One older than `KEEP_MS` is returned once, marked
 *  `expired` (to say so), and dropped. */
export function kept(storage: Storage, userId: string, now = Date.now()): { pending: PendingWrapUp; expired: boolean } | null {
	let raw: string | null;
	try {
		raw = storage.getItem(keyOf(userId));
	} catch {
		return null;
	}
	if (!raw) return null;
	let k: Kept;
	try {
		k = JSON.parse(raw) as Kept;
	} catch {
		dropKept(storage, userId);
		return null;
	}
	if (!k?.pending?.personId || k.pending.source !== 'phone' || typeof k.at !== 'number') {
		dropKept(storage, userId);
		return null;
	}
	const expired = now - k.at > KEEP_MS;
	if (expired) dropKept(storage, userId);
	return { pending: k.pending, expired };
}
