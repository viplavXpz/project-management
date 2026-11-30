/**
 * The upload engine, run in a module Web Worker (D2) so a 10 GB upload never blocks the page.
 *
 * - **Parts:** four PUTs in flight, straight to the bucket through presigned URLs that the API
 *   signs in batches of at most 50. A failed part is retried six times (1, 2, 4, 8, 16, 32 s); a
 *   part URL that has expired answers 400, 401 or 403 (Garage 400, B2 401, AWS 403), which re-signs the
 *   batch without spending a retry. While the browser is offline nothing is spent: the engine
 *   waits for the connection to come back. Each PUT is aborted after 5 minutes.
 * - **SHA-256:** a separate, sequential pass with `hash-wasm` (D6). Its state is posted every
 *   four parts so the page can keep it in IndexedDB and resume the hash after a closed tab.
 *   Without WASM the upload still works and the server alone verifies the file.
 * - **Pause** aborts the parts in flight (they are sent again on resume) and halts the hash.
 *
 * The page does the rest (begin, complete, attach to the version). The engine is a class with
 * its network, clock and hasher injected, so vitest drives it in Node; the bottom of this file
 * wires it to the real worker scope.
 */
import { createSHA256 } from 'hash-wasm';
import {
	HASH_SAVE_EVERY_PARTS,
	MAX_PARTS_PER_REQUEST,
	MAX_RESIGNS_PER_PART,
	PARALLEL_PARTS,
	PART_TIMEOUT_MS,
	RETRY_DELAYS_MS,
	URL_MARGIN_MS,
	partRange,
	remainingParts,
	sentBytes
} from './plan';

/** What the page asks the worker to upload. */
export interface StartJob {
	uploadId: string;
	file: Blob;
	size: number;
	partBytes: number;
	parts: number;
	/** Parts storage already holds (resume). */
	partsDone: number[];
	/** A saved `hash-wasm` state covering the first `hashedBytes` bytes, or null. */
	hashState: Uint8Array | null;
	hashedBytes: number;
	/** The whole file's SHA-256 when an earlier run already finished it. */
	knownSha256?: string | null;
}

export type ToWorker =
	| { type: 'start'; job: StartJob }
	| { type: 'pause' }
	| { type: 'resume' }
	| { type: 'offline' }
	| { type: 'online' }
	| { type: 'stop' };

export type FromWorker =
	| { type: 'progress'; sent: number }
	| { type: 'part-done'; number: number }
	| { type: 'parts-sent' }
	| { type: 'hash-progress'; hashedBytes: number }
	| { type: 'hash-state'; state: Uint8Array; hashedBytes: number }
	| { type: 'hash-done'; sha256: string | null }
	| { type: 'offline' }
	| { type: 'online' }
	| { type: 'failed'; code: string | null; status: number | null; retryable: boolean };

export interface SignedUrl {
	number: number;
	url: string;
	expires_at: string;
}

export type SignResult = { ok: true; parts: SignedUrl[] } | { ok: false; status: number; code: string | null };

export interface Hasher {
	init(): void;
	update(data: Uint8Array): void;
	save(): Uint8Array;
	load(state: Uint8Array): void;
	digest(): string;
}

export interface EngineDeps {
	signParts(numbers: number[]): Promise<SignResult>;
	/** PUT `body`; resolves to the HTTP status, or 0 for a network error, timeout or abort. */
	putPart(url: string, body: Blob, onProgress: (loaded: number) => void, signal: AbortSignal): Promise<number>;
	sleep(ms: number, signal: AbortSignal): Promise<void>;
	now(): number;
	isOnline(): boolean;
	createHasher(): Promise<Hasher | null>;
	emit(message: FromWorker): void;
}

/** SHA-256 from `hash-wasm`, whose state can be saved and loaded. */
export async function wasmHasher(): Promise<Hasher> {
	const h = await createSHA256();
	return {
		init: () => void h.init(),
		update: (d) => void h.update(d),
		save: () => h.save(),
		load: (s) => void h.load(s),
		digest: () => h.digest('hex')
	};
}

const PAUSED = Symbol('paused');

class Fatal {
	constructor(
		readonly code: string | null,
		readonly status: number | null,
		readonly retryable: boolean
	) {}
}

interface CachedUrl {
	url: string;
	expiresAt: number;
	batch: number;
}

export class UploadEngine {
	private job!: StartJob;
	private queue: number[] = [];
	/** Parts a lane has taken and not finished. */
	private taken = new Set<number>();
	private done = new Set<number>();
	private inflight = new Map<number, number>();
	private urls = new Map<number, CachedUrl>();
	private batchNo = 0;
	private signing: Promise<void> | null = null;
	private paused = false;
	private stopped = false;
	private failed = false;
	private online = true;
	private offlineShown = false;
	private controller = new AbortController();
	private partsRun: Promise<void> = Promise.resolve();
	private partsSent = false;
	private hashFinished = false;
	private wake: (() => void)[] = [];
	private lastProgress = -Infinity;
	private settle: (result: 'done' | 'failed' | 'stopped') => void = () => {};

	constructor(private readonly deps: EngineDeps) {}

	/** Upload the job; resolves once every part is stored and the hash is known, or on failure. */
	run(job: StartJob): Promise<'done' | 'failed' | 'stopped'> {
		this.job = job;
		const finished = new Promise<'done' | 'failed' | 'stopped'>((resolve) => (this.settle = resolve));
		for (const n of job.partsDone) if (n >= 1 && n <= job.parts) this.done.add(n);
		this.queue = remainingParts(job.parts, this.done);
		this.progress(true);
		this.partsRun = this.runLanes();
		void this.hashAll();
		return finished;
	}

	pause() {
		if (this.paused || this.stopped || this.failed) return;
		this.paused = true;
		this.controller.abort();
		this.wakeAll();
	}

	resume() {
		if (!this.paused || this.stopped || this.failed) return;
		this.paused = false;
		this.controller = new AbortController();
		this.lastProgress = -Infinity;
		this.wakeAll();
		// The lanes of the paused run put their parts back first; then new lanes start.
		this.partsRun = this.partsRun.then(() => this.runLanes());
	}

	setOnline(online: boolean) {
		this.online = online;
		if (this.stopped || this.failed) return;
		if (this.paused) {
			// The row shows "paused", not "offline": once the connection is back, a later loss
			// must be shown again (F-4).
			if (online) this.offlineShown = false;
			return;
		}
		// Say so at once: parts in flight on a lost connection may only fail much later.
		if (!online && !this.offlineShown) {
			this.offlineShown = true;
			this.deps.emit({ type: 'offline' });
		} else if (online && this.offlineShown && this.isOnline()) {
			this.offlineShown = false;
			this.deps.emit({ type: 'online' });
		}
		if (online) this.wakeAll();
	}

	stop() {
		this.stopped = true;
		this.controller.abort();
		this.wakeAll();
		this.settle('stopped');
	}

	// -----------------------------------------------------------------------------------------

	private wakeAll() {
		const waiting = this.wake;
		this.wake = [];
		for (const w of waiting) w();
	}

	/** Resolves on the next resume, online or stop. */
	private woken(): Promise<void> {
		return new Promise((r) => this.wake.push(r));
	}

	private isOnline() {
		return this.online && this.deps.isOnline();
	}

	private check(signal: AbortSignal) {
		if (this.stopped || this.failed || this.paused || signal.aborted) throw PAUSED;
	}

	private progress(force = false) {
		const now = this.deps.now();
		if (!force && now - this.lastProgress < 200) return;
		this.lastProgress = now;
		let sent = sentBytes(this.done, this.job.size, this.job.partBytes);
		for (const b of this.inflight.values()) sent += b;
		this.deps.emit({ type: 'progress', sent: Math.min(sent, this.job.size) });
	}

	private fail(e: unknown) {
		if (this.failed || this.stopped) return;
		this.failed = true;
		this.controller.abort();
		this.wakeAll();
		const f = e instanceof Fatal ? e : new Fatal(null, null, true);
		this.deps.emit({ type: 'failed', code: f.code, status: f.status, retryable: f.retryable });
		this.settle('failed');
	}

	private maybeDone() {
		if (this.partsSent && this.hashFinished && !this.failed && !this.stopped) this.settle('done');
	}

	private async runLanes(): Promise<void> {
		if (this.paused || this.stopped || this.failed) return;
		const signal = this.controller.signal;
		const lanes = Array.from({ length: PARALLEL_PARTS }, () => this.lane(signal));
		await Promise.all(lanes);
		if (!this.partsSent && this.done.size >= this.job.parts) {
			this.partsSent = true;
			this.progress(true);
			this.deps.emit({ type: 'parts-sent' });
			this.maybeDone();
		}
	}

	private async lane(signal: AbortSignal): Promise<void> {
		for (;;) {
			if (this.paused || this.stopped || this.failed || signal.aborted) return;
			const n = this.queue.shift();
			if (n === undefined) return;
			this.taken.add(n);
			try {
				await this.uploadPart(n, signal);
				this.taken.delete(n);
			} catch (e) {
				this.taken.delete(n);
				this.inflight.delete(n);
				if (e === PAUSED) {
					if (!this.done.has(n)) this.queue.unshift(n);
					return;
				}
				this.fail(e);
				return;
			}
		}
	}

	private async waitOnline(signal: AbortSignal) {
		if (this.isOnline()) return;
		if (!this.offlineShown) {
			this.offlineShown = true;
			this.deps.emit({ type: 'offline' });
		}
		while (!this.isOnline()) {
			this.check(signal);
			await Promise.race([this.deps.sleep(1000, signal), this.woken()]);
		}
		this.check(signal);
		if (this.offlineShown) {
			this.offlineShown = false;
			this.deps.emit({ type: 'online' });
		}
	}

	private async uploadPart(n: number, signal: AbortSignal) {
		let attempt = 0;
		let resigns = 0;
		for (;;) {
			this.check(signal);
			await this.waitOnline(signal);
			const url = await this.urlFor(n, signal);
			const { start, end } = partRange(n, this.job.size, this.job.partBytes);
			this.inflight.set(n, 0);
			let status: number;
			try {
				status = await this.deps.putPart(
					url,
					this.job.file.slice(start, end),
					(loaded) => {
						if (this.inflight.has(n)) {
							this.inflight.set(n, Math.min(loaded, end - start));
							this.progress();
						}
					},
					signal
				);
			} catch {
				status = 0;
			}
			this.inflight.delete(n);
			if (status >= 200 && status < 300) {
				this.done.add(n);
				this.progress(true);
				this.deps.emit({ type: 'part-done', number: n });
				return;
			}
			this.check(signal);
			if ((status === 400 || status === 401 || status === 403) && resigns < MAX_RESIGNS_PER_PART) {
				resigns += 1;
				this.forgetBatch(n);
				continue;
			}
			if (status === 0 && !this.isOnline()) continue;
			if (attempt >= RETRY_DELAYS_MS.length) throw new Fatal('part_failed', status || null, true);
			await this.deps.sleep(RETRY_DELAYS_MS[attempt++], signal);
		}
	}

	/** Drop the cached URLs signed together with part `n`'s (an expired batch). */
	private forgetBatch(n: number) {
		const batch = this.urls.get(n)?.batch;
		for (const [k, v] of this.urls) if (v.batch === batch) this.urls.delete(k);
	}

	private fresh(n: number): string | null {
		const c = this.urls.get(n);
		return c && c.expiresAt - this.deps.now() > URL_MARGIN_MS ? c.url : null;
	}

	private async urlFor(n: number, signal: AbortSignal): Promise<string> {
		for (;;) {
			const url = this.fresh(n);
			if (url) return url;
			if (this.signing) {
				await this.signing;
				this.check(signal);
				continue;
			}
			// This part, the other lanes' parts and the next waiting parts without a usable URL,
			// at most 50.
			const want = [n, ...this.taken, ...this.queue]
				.filter((q, i, all) => all.indexOf(q) === i && (q === n || !this.fresh(q)))
				.slice(0, MAX_PARTS_PER_REQUEST);
			const run = this.sign(want, signal);
			this.signing = run.then(
				() => undefined,
				() => undefined
			);
			try {
				await run;
			} finally {
				this.signing = null;
			}
		}
	}

	private async sign(numbers: number[], signal: AbortSignal) {
		let attempt = 0;
		for (;;) {
			this.check(signal);
			await this.waitOnline(signal);
			const res = await this.deps.signParts(numbers).catch((): SignResult => ({ ok: false, status: 0, code: null }));
			if (res.ok) {
				const batch = ++this.batchNo;
				for (const p of res.parts) {
					const expiresAt = Date.parse(p.expires_at);
					this.urls.set(p.number, { url: p.url, expiresAt: Number.isFinite(expiresAt) ? expiresAt : 0, batch });
				}
				// A URL that comes back already inside the margin (a very short server TTL) is used
				// as it is, once, instead of signing it again and again.
				for (const p of res.parts) {
					const c = this.urls.get(p.number);
					if (c && c.expiresAt - this.deps.now() <= URL_MARGIN_MS) c.expiresAt = this.deps.now() + URL_MARGIN_MS + 1;
				}
				return;
			}
			const retryable = res.status === 0 || res.status >= 500 || res.status === 429;
			if (!retryable) throw new Fatal(res.code, res.status, false);
			if (res.status === 0 && !this.isOnline()) continue;
			if (attempt >= RETRY_DELAYS_MS.length) throw new Fatal(res.code, res.status || null, true);
			await this.deps.sleep(RETRY_DELAYS_MS[attempt++], signal);
		}
	}

	private async untilRunning() {
		while (this.paused && !this.stopped && !this.failed) await this.woken();
	}

	private async hashAll() {
		const { file, size, partBytes } = this.job;
		const finish = (sha256: string | null) => {
			if (this.stopped || this.failed) return;
			this.hashFinished = true;
			this.deps.emit({ type: 'hash-done', sha256 });
			this.maybeDone();
		};
		// A resumed upload whose whole hash was already worked out does not read the file again.
		if (this.job.knownSha256) {
			await Promise.resolve();
			return finish(this.job.knownSha256);
		}
		let hasher: Hasher | null = null;
		try {
			hasher = await this.deps.createHasher();
		} catch {
			hasher = null;
		}
		if (!hasher) return finish(null);
		try {
			let pos = 0;
			if (this.job.hashState && this.job.hashedBytes > 0 && this.job.hashedBytes <= size) {
				try {
					hasher.load(this.job.hashState);
					pos = this.job.hashedBytes;
				} catch {
					hasher.init();
					pos = 0;
				}
			} else {
				hasher.init();
			}
			let chunks = 0;
			while (pos < size) {
				await this.untilRunning();
				if (this.stopped || this.failed) return;
				const end = Math.min(size, pos + partBytes);
				hasher.update(new Uint8Array(await file.slice(pos, end).arrayBuffer()));
				pos = end;
				chunks += 1;
				this.deps.emit({ type: 'hash-progress', hashedBytes: pos });
				if (chunks % HASH_SAVE_EVERY_PARTS === 0 && pos < size) {
					this.deps.emit({ type: 'hash-state', state: hasher.save(), hashedBytes: pos });
				}
			}
			finish(hasher.digest());
		} catch {
			// Unreadable or WASM failed midway: the server verifies the file on its own.
			finish(null);
		}
	}
}

// ---------------------------------------------------------------------------------------------
// Real dependencies and the worker scope
// ---------------------------------------------------------------------------------------------

function putWithXhr(url: string, body: Blob, onProgress: (loaded: number) => void, signal: AbortSignal): Promise<number> {
	return new Promise((resolve) => {
		if (signal.aborted) return resolve(0);
		const xhr = new XMLHttpRequest();
		xhr.open('PUT', url);
		xhr.timeout = PART_TIMEOUT_MS;
		xhr.upload.onprogress = (e) => onProgress(e.loaded);
		xhr.onload = () => resolve(xhr.status);
		xhr.onerror = xhr.ontimeout = xhr.onabort = () => resolve(0);
		signal.addEventListener('abort', () => xhr.abort(), { once: true });
		// The URL is a bearer credential: it is never logged.
		xhr.send(body);
	});
}

function signWith(uploadId: string) {
	return async (parts: number[]): Promise<SignResult> => {
		let res: Response;
		try {
			res = await fetch(`/api/uploads/${encodeURIComponent(uploadId)}/parts`, {
				method: 'POST',
				headers: { 'content-type': 'application/json' },
				body: JSON.stringify({ parts }),
				credentials: 'same-origin'
			});
		} catch {
			return { ok: false, status: 0, code: null };
		}
		let body: { parts?: SignedUrl[]; error?: string } | null = null;
		try {
			body = await res.json();
		} catch {
			body = null;
		}
		if (res.ok && body?.parts) return { ok: true, parts: body.parts };
		return { ok: false, status: res.ok ? 500 : res.status, code: body?.error ?? null };
	};
}

function sleep(ms: number, signal: AbortSignal): Promise<void> {
	return new Promise((resolve) => {
		const t = setTimeout(resolve, ms);
		signal.addEventListener(
			'abort',
			() => {
				clearTimeout(t);
				resolve();
			},
			{ once: true }
		);
	});
}

interface WorkerScope {
	onmessage: ((e: MessageEvent<ToWorker>) => void) | null;
	postMessage(message: FromWorker, transfer?: Transferable[]): void;
	navigator: { onLine: boolean };
}

const scope = globalThis as unknown as WorkerScope & { WorkerGlobalScope?: unknown };

if (typeof scope.WorkerGlobalScope !== 'undefined') {
	let engine: UploadEngine | null = null;
	scope.onmessage = (e) => {
		const msg = e.data;
		switch (msg.type) {
			case 'start':
				engine?.stop();
				engine = new UploadEngine({
					signParts: signWith(msg.job.uploadId),
					putPart: putWithXhr,
					sleep,
					now: () => Date.now(),
					isOnline: () => scope.navigator.onLine !== false,
					createHasher: wasmHasher,
					emit: (m) => scope.postMessage(m)
				});
				void engine.run(msg.job);
				break;
			case 'pause':
				engine?.pause();
				break;
			case 'resume':
				engine?.resume();
				break;
			case 'offline':
				engine?.setOnline(false);
				break;
			case 'online':
				engine?.setOnline(true);
				break;
			case 'stop':
				engine?.stop();
				engine = null;
				break;
		}
	};
}
