/**
 * The calling layout's queue, read from Today (`GET /api/sales/today`) when the layout opens and
 * again on Today's live hint (`sales_today`: a move, a park, a status, a cover), so a lead that
 * left the list leaves the column. Each read is merged into what is shown (`mergeQueue`): the
 * order stays under the rep. Whoever shows the queue owns one feed (the lead page today); a new
 * feed starts from Today's order again. A preview reads once (R15: every preview read writes an
 * audit row). A failed read keeps what is shown.
 */
import { api } from '$lib/api/client';
import { onLive } from '$lib/live/connection.svelte';
import { SvelteSet } from 'svelte/reactivity';
import { mergeQueue, position, queueOf, type QueueRow } from './calling-queue';

type Listed = Parameters<typeof queueOf>[0];

export interface FeedDeps {
	/** Today, or null when the server said no. May throw (offline). */
	read: () => Promise<Listed | null>;
	/** Call `fn` on Today's live hints; returns the way to stop. */
	listen: (fn: () => void) => () => void;
}

const live: FeedDeps = {
	async read() {
		const res = await api(fetch, '/api/sales/today');
		return res.ok ? ((await res.json()) as Listed) : null;
	},
	listen: (fn) => onLive(['sales_today'], () => fn())
};

export class QueueFeed {
	rows = $state<QueueRow[]>([]);
	/** The first answer is in. */
	ready = $state(false);
	/** The last read failed (what is shown is kept). */
	failed = $state(false);
	/** Leads whose outcome was saved here: ticked at once, kept when Today no longer lists them. */
	#saved = new SvelteSet<string>();
	/** Every lead seen, in its place, those Today no longer lists included (a lead saved just
	 *  after a read dropped it comes back where it was). */
	#all: QueueRow[] = [];
	/** The leads Today listed in the last answer. */
	#listed = new Set<string>();
	/** Whether each lead was listed when its save began (Save and next decides by that, not by a
	 *  read that landed during the save: the save itself can take the lead out of Today). */
	#listedAtSave = new Map<string, boolean>();
	#asked = 0;
	#deps: FeedDeps;

	constructor(deps: FeedDeps = live) {
		this.#deps = deps;
	}

	/** Read Today now. An older answer never replaces a newer one. */
	async load(): Promise<void> {
		const asked = ++this.#asked;
		let today: Listed | null = null;
		try {
			today = await this.#deps.read();
		} catch {
			today = null;
		}
		if (asked !== this.#asked) return;
		if (!today) {
			this.failed = true;
			return;
		}
		const fresh = queueOf(today);
		this.#all = mergeQueue(this.#all, fresh, this.#saved, new Set(this.#all.map((r) => r.id)));
		this.#listed = new Set(fresh.map((r) => r.id));
		this.#show();
		this.failed = false;
		this.ready = true;
	}

	/** What the column shows: the leads Today lists, and those saved here. */
	#show() {
		this.rows = this.#all
			.filter((r) => this.#listed.has(r.id) || this.#saved.has(r.id))
			.map((r) => (this.#saved.has(r.id) && !r.done ? { ...r, done: true } : r));
	}

	/** The first read, then on every hint (not in a preview). Returns the way to stop. */
	start({ preview = false }: { preview?: boolean } = {}): () => void {
		void this.load();
		return preview ? () => {} : this.#deps.listen(() => void this.load());
	}

	/** The outcome of `id` was saved here: tick it now. */
	saved(id: string) {
		this.#saved.add(id);
		this.#show();
	}

	/** A save of `id` begins: note whether the column lists it now. */
	saving(id: string) {
		this.#listedAtSave.set(id, this.rows.some((r) => r.id === id));
	}

	/** Save and next: `id` was saved; read Today again and give the next lead not done after it,
	 *  or, when the column showed it no longer in the list as the save began, the first lead not
	 *  done (null after the last one). If the read fails, the queue as shown decides. */
	async nextAfter(id: string): Promise<QueueRow | null> {
		const gone = !(this.#listedAtSave.get(id) ?? this.rows.some((r) => r.id === id));
		this.#listedAtSave.delete(id);
		this.saved(id);
		await this.load();
		return position(gone ? this.rows.filter((r) => r.id !== id) : this.rows, id).next;
	}
}
