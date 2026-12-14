/**
 * The last page outside Settings, for "Back to app" (`backFromSettings`): kept per tab in
 * `sessionStorage`, so a reload in Settings still finds the way back. The layout notes every
 * page it shows; Settings and the old settings addresses are not noted.
 */
import { inSettings, oldSettingsAddress } from './items';

export const LAST_OUTSIDE_KEY = 'xp.last-outside';

type Store = Pick<Storage, 'getItem' | 'setItem'> | null;

export class LastOutside {
	value = $state<string | null>(null);
	#store: Store;

	constructor(store: Store) {
		this.#store = store;
		try {
			this.value = store?.getItem(LAST_OUTSIDE_KEY) ?? null;
		} catch {
			this.value = null;
		}
	}

	/** A page was shown: `address` is its path with the query (and fragment, if any). */
	note(address: string) {
		const path = address.split(/[?#]/, 1)[0];
		if (inSettings(path) || oldSettingsAddress(path) !== null) return;
		this.value = address;
		try {
			this.#store?.setItem(LAST_OUTSIDE_KEY, address);
		} catch {
			// Not kept: this page still knows it.
		}
	}
}

function storage(): Store {
	try {
		return typeof sessionStorage === 'undefined' ? null : sessionStorage;
	} catch {
		return null;
	}
}

/** The way back of this tab. */
export const lastOutside = new LastOutside(storage());
