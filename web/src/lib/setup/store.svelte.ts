/**
 * This tab's setup checklist (`GET /api/setup`) and the person's "Hide from the sidebar" mark.
 * Read once when the page loads and again after the person leaves a Settings page, where every
 * item is fixed (`rereadAfter`); the Setup page hands over its own answer. In a role or person
 * preview only the first read (R15: every preview read writes an audit row). A failed read draws
 * no block rather than a wrong one.
 */
import { api } from '$lib/api/client';
import type { components } from '$lib/api/schema';
import { HIDDEN_KEY, hiddenFor, normalize, rereadAfter, withHidden, type SetupItem } from './setup';

export interface SetupDeps {
	/** The person's items, or null when the server said no. May throw (offline). */
	read: () => Promise<SetupItem[] | null>;
	/** Where the hidden mark is kept; null where there is none (the server). */
	storage: () => Pick<Storage, 'getItem' | 'setItem'> | null;
}

export class Setup {
	/** Null until the first answer (and after a failed one): no block. */
	items = $state<SetupItem[] | null>(null);
	#raw = $state<string | null>(null);
	/** Whose hide mark counts; null in a preview, where it is ignored (M3, R43). */
	#person = $state<string | null>(null);
	#deps: SetupDeps;
	#asked = 0;
	#preview = false;
	/** Started (the studio side's layout): a client never reads. */
	#on = false;

	constructor(deps: SetupDeps) {
		this.#deps = deps;
	}

	/** Whether this person hid the block. */
	get hidden(): boolean {
		return hiddenFor(this.#raw, this.#person);
	}

	/** Read now. An older answer never replaces a newer one. */
	async refresh() {
		const asked = ++this.#asked;
		let next: SetupItem[] | null = null;
		try {
			next = await this.#deps.read();
		} catch {
			next = null;
		}
		if (asked === this.#asked) this.items = next;
	}

	/** The page loaded (the layout mounted): whose mark to read, and the first read. Returns the
	 *  way to stop: the answer is forgotten (the next person on this tab never sees it). */
	start({ person, preview }: { person: string; preview: boolean }): () => void {
		this.#person = preview ? null : person;
		this.#preview = preview;
		try {
			this.#raw = this.#deps.storage()?.getItem(HIDDEN_KEY) ?? null;
		} catch {
			this.#raw = null;
		}
		this.#on = true;
		void this.refresh();
		return () => {
			this.#on = false;
			++this.#asked;
			this.items = null;
		};
	}

	/** After a move inside the app (paths): read again on leaving a Settings page; never in a preview. */
	moved(from: string | null, to: string) {
		if (this.#on && !this.#preview && rereadAfter(from, to)) void this.refresh();
	}

	/** The Setup page's own answer, so the block and the page agree. */
	give(items: SetupItem[]) {
		++this.#asked;
		this.items = items;
	}

	/** "Hide from the sidebar" / "Show in the sidebar" for this person, on this browser. */
	setHidden(hidden: boolean) {
		if (this.#person === null) return;
		this.#raw = withHidden(this.#raw, this.#person, hidden);
		try {
			this.#deps.storage()?.setItem(HIDDEN_KEY, this.#raw);
		} catch {
			// Storage refused (private mode): it holds for this page only.
		}
	}
}

/** The checklist of this tab. */
export const setup = new Setup({
	read: async () => {
		const res = await api(fetch, '/api/setup');
		if (!res.ok) return null;
		return ((await res.json()) as components['schemas']['SetupView']).items.map(normalize);
	},
	storage: () => (typeof localStorage === 'undefined' ? null : localStorage)
});
