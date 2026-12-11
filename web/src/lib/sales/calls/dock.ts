/**
 * Two small state machines of the phone dock (`PhoneDock.svelte`), plain so the unit tests run
 * them (F3 review round 1).
 *
 * - `watchHolder`: while this tab waits for the phone's Web Lock, is another tab holding it? Asked
 *   again every so often until the answer is yes, this tab becomes the phone, or it stops: two tabs
 *   electing at once can both ask before either holds the lock.
 * - `Registrar`: one softphone registration at a time. Each start is newer than the last; the
 *   callbacks of an older softphone (a late "unregistered" from the one Reconnect stopped) are
 *   ignored, and Reconnect does nothing while a registration is under way.
 */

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
	#onWaiting: (waiting: boolean) => void;

	constructor(onWaiting: (waiting: boolean) => void = () => {}) {
		this.#onWaiting = onWaiting;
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

	/** Register again ("Reconnect"). False, and nothing done, while a registration is under way. */
	reconnect(start: (live: Live) => Promise<S>): boolean {
		if (this.#waiting) return false;
		this.stop();
		void this.open(start).catch(() => {});
		return true;
	}

	#setWaiting(w: boolean) {
		if (this.#waiting === w) return;
		this.#waiting = w;
		this.#onWaiting(w);
	}
}
