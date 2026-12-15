/**
 * The pending wrap-up after a call (contract C6). State only: lane A's `WrapUpHost` draws the
 * card; lane C's call card and the "Call from my phone" item open it.
 *
 * Until it is saved there is exactly one pending wrap-up; opening one for another person is
 * refused (no new call while a wrap-up waits), the same person is allowed ("Call again").
 */
import { createSubscriber } from 'svelte/reactivity';
import type { CallSource } from './types';
import { dropKept, keep, kept } from './wrapup-keep';

export interface PendingWrapUp {
	personId: string;
	callId?: string;
	/** Unknown (undefined) until the provider says; the card then shows both forms. */
	connected?: boolean;
	source: CallSource;
	/** The person's name, to say who a kept call was with when it can no longer be wrapped up. */
	name?: string;
	/** "Call from my phone": one key per press (kept across a reload), sent with the save, so the
	 *  same press saved twice is one call and a new press is a new call (CRM feedback, 14 Dec). */
	key?: string;
}

// Plain state made reactive with `createSubscriber` (no runes here, so the unit tests can run it
// without the Svelte compiler): reading `pending` in a component or effect re-runs on change.
let current: PendingWrapUp | null = null;
let changed: (() => void) | null = null;
const subscribe = createSubscriber((update) => {
	changed = update;
	return () => {
		changed = null;
	};
});

// Where a phone call's wrap-up is kept across a reload (set by `remember`).
let store: { storage: Storage; userId: string } | null = null;

function set(next: PendingWrapUp | null) {
	current = next;
	if (store) {
		if (next) keep(store.storage, store.userId, next);
		else dropKept(store.storage, store.userId);
	}
	changed?.();
}

export const wrapUp = {
	/** The wrap-up waiting to be saved, if any. */
	get pending(): PendingWrapUp | null {
		subscribe();
		return current;
	},
	/** Open a wrap-up. False (and nothing changes) while another person's one is pending. */
	open(w: PendingWrapUp): boolean {
		if (current && current.personId !== w.personId) return false;
		set({ ...w });
		return true;
	},
	close(): void {
		set(null);
	},
	/** Keep a "Call from my phone" wrap-up in `storage` for `userId` from now on, and bring back
	 *  one kept before a reload. One too old to bring back is returned as `expired`, to say so.
	 *  `remember(null, '')` stops keeping (sign-out, tests). */
	remember(
		storage: Storage | null,
		userId: string,
		now = Date.now()
	): { restored: boolean; expired: PendingWrapUp | null } {
		store = storage && userId ? { storage, userId } : null;
		if (!store || current) return { restored: false, expired: null };
		const k = kept(store.storage, store.userId, now);
		if (!k) return { restored: false, expired: null };
		if (k.expired) return { restored: false, expired: k.pending };
		current = { ...k.pending };
		changed?.();
		return { restored: true, expired: null };
	}
};
