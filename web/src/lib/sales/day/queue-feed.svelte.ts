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
import { repZone } from '../rep-zone';
import { mergeQueue, position, queueOf, savedDone, type QueueRow } from './calling-queue';
import { atNow, nextWake } from './today';

type Listed = Parameters<typeof queueOf>[0];

export interface FeedDeps {
	/** Today, or null when the server said no. May throw (offline). */
	read: () => Promise<Listed | null>;
	/** Call `fn` on Today's live hints; returns the way to stop. */
	listen: (fn: () => void) => () => void;
	/** The rep's calendar day, for whether a next action is due. */
	day?: () => string;
}

const live: FeedDeps = {
	async read() {
		const res = await api(fetch, '/api/sales/today');
		return res.ok ? ((await res.json()) as Listed) : null;
	},
	listen: (fn) => onLive(['sales_today'], () => fn()),
	day: () => repZone.today()
};

/** Read again a moment after a held lead's calling hours begin (the server's clock may be a
 *  second behind ours). */
const WAKE_SLACK_MS = 2_000;
/** setTimeout's longest wait; a later wake is set again when it fires. */
const MAX_WAIT_MS = 2 ** 31 - 1;

export class QueueFeed {
	rows = $state<QueueRow[]>([]);
	/** The first answer is in. */
	ready = $state(false);
	/** The last read failed (what is shown is kept). */
	failed = $state(false);
	/** Leads whose outcome was saved here, and when (ms): ticked at once, kept when Today no
	 *  longer lists them; untick again when Today lists them in a section they came into after
	 *  the save (a call-back for later today: audit 23 Dec). */
	#saved = new Map<string, number>();
	/** Today's last answer, as rows (for when each lead came into its section). */
	#fresh: QueueRow[] = [];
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
	/** The read when the first held lead's calling hours begin. */
	#wake: ReturnType<typeof setTimeout> | null = null;
	#stopped = false;
	/** A preview reads once (R15): no wake either. */
	#preview = false;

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
		const at = atNow(this.#deps.day?.());
		const fresh = queueOf(today, at);
		this.#wakeAt(nextWake(today.sections.flatMap((s) => s.items), at), at.now);
		this.#fresh = fresh;
		this.#all = mergeQueue(this.#all, fresh, savedDone(this.#saved, fresh), new Set(this.#all.map((r) => r.id)));
		this.#listed = new Set(fresh.map((r) => r.id));
		this.#show();
		this.failed = false;
		this.ready = true;
	}

	/** What the column shows: the leads Today lists, and those saved here. */
	#show() {
		const done = savedDone(this.#saved, this.#fresh);
		this.rows = this.#all
			.filter((r) => this.#listed.has(r.id) || this.#saved.has(r.id))
			.map((r) => (done.has(r.id) && !r.done ? { ...r, done: true } : r));
	}

	/** A held lead wakes up when its calling hours begin: Today is read again then, so it is
	 *  offered next without a hint. */
	#wakeAt(callsFrom: string | null, now: number) {
		if (this.#wake !== null) clearTimeout(this.#wake);
		this.#wake = null;
		if (callsFrom === null || this.#stopped || this.#preview) return;
		const wait = Math.min(MAX_WAIT_MS, Math.max(0, Date.parse(callsFrom) - now) + WAKE_SLACK_MS);
		this.#wake = setTimeout(() => {
			this.#wake = null;
			void this.load();
		}, wait);
	}

	/** The first read, then on every hint (not in a preview). Returns the way to stop. */
	start({ preview = false }: { preview?: boolean } = {}): () => void {
		this.#stopped = false;
		this.#preview = preview;
		void this.load();
		const unlisten = preview ? () => {} : this.#deps.listen(() => void this.load());
		return () => {
			this.#stopped = true;
			this.#wakeAt(null, 0);
			unlisten();
		};
	}

	/** The outcome of `id` was saved here: tick it now. */
	saved(id: string) {
		this.#saved.set(id, Date.now());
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
