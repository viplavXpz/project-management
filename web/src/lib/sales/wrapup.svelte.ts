/**
 * The pending wrap-up after a call (contract C6). State only: lane A's `WrapUpHost` draws the
 * card; lane C's call card and the "Call from my phone" item open it.
 *
 * Until it is saved there is exactly one pending wrap-up; opening one for another person is
 * refused (no new call while a wrap-up waits), the same person is allowed ("Call again").
 */
import { createSubscriber } from 'svelte/reactivity';
import type { CallSource } from './types';

export interface PendingWrapUp {
	personId: string;
	callId?: string;
	/** Unknown (undefined) until the provider says; the card then shows both forms. */
	connected?: boolean;
	source: CallSource;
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

function set(next: PendingWrapUp | null) {
	current = next;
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
	}
};
