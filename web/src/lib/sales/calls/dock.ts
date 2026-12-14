/**
 * Two small state machines of the phone dock (`PhoneDock.svelte`), plain so the unit tests run
 * them (F3 review round 1).
 *
 * - `watchHolder`: while this tab waits for the phone's Web Lock, is another tab holding it? Asked
 *   again every so often until the answer is yes, this tab becomes the phone, or it stops: two tabs
 *   electing at once can both ask before either holds the lock.
 * - `Registrar`: one softphone registration at a time. Each start is newer than the last; every
 *   callback of an older or stopped softphone (a late "registered", an incoming call) is dropped
 *   (R46). A registration counts as under way for at most `REGISTER_DEADLINE_MS`: a provider that
 *   never answers (a websocket that never connects, an SDK that never loads) ends in a timeout the
 *   page can say, not in a wait for good.
 * - `reannounceReady`: a Call refused "not ready" while this browser says Ready means the server
 *   missed the last "ready": say it again at once.
 */

/** The longest a registration counts as under way without an answer. */
export const REGISTER_DEADLINE_MS = 12_000;

/** The server refused a Call as "not ready" (`calling_off`) while the phone says it is up. */
export function reannounceReady(code: string | undefined, dock: 'off' | 'offline' | 'ready' | 'other_tab'): boolean {
	return code === 'calling_off' && (dock === 'ready' || dock === 'other_tab');
}

type LockQuery = () => Promise<{ held?: { name?: string }[] } | null | undefined>;

/** How often a waiting tab asks again who holds the phone. */
export const HOLDER_EVERY_MS = 750;

export function watchHolder(opts: {
	/** `navigator.locks.query`, when the browser has it. */
	query?: LockQuery;
	name: string;
	/** Still waiting for the lock (not the phone, not stopped). */
	waiting: () => boolean;
	/** Another tab holds the phone (true), or nobody yet (false). */
	onHolder: (holds: boolean) => void;
	every?: number;
}): () => void {
	const { query, name, waiting, onHolder, every = HOLDER_EVERY_MS } = opts;
	if (!query) {
		// No way to tell: the tab that is not the phone says so, as before.
		onHolder(true);
		return () => {};
	}
	let stopped = false;
	let timer: ReturnType<typeof setTimeout> | null = null;
	const ask = async () => {
		timer = null;
		if (stopped || !waiting()) return;
		let holds = false;
		try {
			holds = ((await query())?.held ?? []).some((l) => l.name === name);
		} catch {
			holds = true;
		}
		if (stopped || !waiting()) return;
		onHolder(holds);
		if (!holds) timer = setTimeout(() => void ask(), every);
	};
	void ask();
	return () => {
		stopped = true;
		if (timer) clearTimeout(timer);
	};
}

/** Wrap a softphone callback so it runs only while its softphone is the current one. */
export type Live = <A extends unknown[]>(fn: (...a: A) => void) => (...a: A) => void;

export class Registrar<S extends { stop(): void }> {
	#gen = 0;
	#phone: S | null = null;
	#waiting = false;
	#deadline: ReturnType<typeof setTimeout> | null = null;
	#onWaiting: (waiting: boolean) => void;
	#limit: number;
	#onTimeout: () => void;

	constructor(onWaiting: (waiting: boolean) => void = () => {}, limit = REGISTER_DEADLINE_MS, onTimeout: () => void = () => {}) {
		this.#onWaiting = onWaiting;
		this.#limit = limit;
		this.#onTimeout = onTimeout;
	}

	/** The current softphone, once started. */
	get phone(): S | null {
		return this.#phone;
	}

	/** A registration is under way (started, no answer from the provider yet). */
	get waiting(): boolean {
		return this.#waiting;
	}

	/** Start a registration, newer than any before. Rejects as `start` does (when still current). */
	async open(start: (live: Live) => Promise<S>): Promise<void> {
		const gen = ++this.#gen;
		this.#setWaiting(true);
		const deadline = setTimeout(() => {
			// Only the current registration's own deadline counts.
			if (gen !== this.#gen || !this.#waiting) return;
			this.#setWaiting(false);
			this.#onTimeout();
		}, this.#limit);
		this.#deadline = deadline;
		const live: Live =
			(fn) =>
			(...a) => {
				if (gen === this.#gen) fn(...a);
			};
		try {
			const s = await start(live);
			if (gen !== this.#gen) {
				s.stop();
				return;
			}
			this.#phone = s;
		} catch (e) {
			if (gen !== this.#gen) return;
			this.#setWaiting(false);
			throw e;
		}
	}

	/** The provider answered the current registration (registered, or not). */
	answered() {
		this.#setWaiting(false);
	}

	/** Stop the current softphone; every older callback is ignored from now on. */
	stop() {
		this.#gen++;
		this.#phone?.stop();
		this.#phone = null;
		this.#setWaiting(false);
	}

	#setWaiting(w: boolean) {
		if (!w && this.#deadline) {
			clearTimeout(this.#deadline);
			this.#deadline = null;
		}
		if (this.#waiting === w) return;
		this.#waiting = w;
		this.#onWaiting(w);
	}
}
