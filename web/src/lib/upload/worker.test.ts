import { createHash } from 'node:crypto';
import { describe, expect, it } from 'vitest';
import { RETRY_DELAYS_MS } from './plan';
import { UploadEngine, wasmHasher, type EngineDeps, type FromWorker, type StartJob } from './worker';

const T0 = Date.parse('2026-12-01T09:00:00Z');

function bytes(size: number): Uint8Array {
	const b = new Uint8Array(size);
	for (let i = 0; i < size; i++) b[i] = (i * 31 + 7) % 251;
	return b;
}

const sha = (b: Uint8Array) => createHash('sha256').update(b).digest('hex');

interface Harness {
	deps: EngineDeps;
	events: FromWorker[];
	sleeps: number[];
	signCalls: number[][];
	puts: number[];
	maxInFlight: () => number;
	setOnline: (v: boolean) => void;
	advance: (ms: number) => void;
}

/** Fake network and clock; `put(n, url, attempt)` decides each PUT's status (default 200). */
function harness(
	options: {
		put?: (n: number, url: string, attempt: number) => number | Promise<number>;
		sign?: (nums: number[], call: number) => Awaited<ReturnType<EngineDeps['signParts']>> | null;
		onSleep?: (ms: number, count: number) => void;
		hasher?: boolean;
	} = {}
): Harness {
	const events: FromWorker[] = [];
	const sleeps: number[] = [];
	const signCalls: number[][] = [];
	const puts: number[] = [];
	const attempts = new Map<number, number>();
	let inFlight = 0;
	let max = 0;
	let online = true;
	let now = T0;
	const deps: EngineDeps = {
		async signParts(nums) {
			signCalls.push(nums);
			const custom = options.sign?.(nums, signCalls.length);
			if (custom) return custom;
			return {
				ok: true,
				parts: nums.map((n) => ({
					number: n,
					url: `memory://part/${n}/${signCalls.length}`,
					expires_at: new Date(T0 + 3600_000).toISOString()
				}))
			};
		},
		async putPart(url, body, onProgress, signal) {
			const n = Number(url.split('/')[3]);
			const attempt = (attempts.get(n) ?? 0) + 1;
			attempts.set(n, attempt);
			puts.push(n);
			inFlight += 1;
			max = Math.max(max, inFlight);
			try {
				await new Promise((r) => setTimeout(r, 1));
				if (signal.aborted) return 0;
				const status = await (options.put?.(n, url, attempt) ?? 200);
				if (signal.aborted) return 0;
				if (status === 200) onProgress(body.size);
				return status;
			} finally {
				inFlight -= 1;
			}
		},
		async sleep(ms) {
			sleeps.push(ms);
			options.onSleep?.(ms, sleeps.length);
			await new Promise((r) => setTimeout(r, 0));
		},
		now: () => now,
		isOnline: () => online,
		createHasher: async () => (options.hasher === false ? null : wasmHasher()),
		emit: (e) => events.push(e)
	};
	return { deps, events, sleeps, signCalls, puts, maxInFlight: () => max, setOnline: (v) => (online = v), advance: (ms) => (now += ms) };
}

function job(data: Uint8Array, partBytes: number, extra: Partial<StartJob> = {}): StartJob {
	return {
		uploadId: 'u1',
		file: new Blob([data as BlobPart]),
		size: data.length,
		partBytes,
		parts: Math.max(1, Math.ceil(data.length / partBytes)),
		partsDone: [],
		hashState: null,
		hashedBytes: 0,
		...extra
	};
}

const doneParts = (events: FromWorker[]) =>
	events.filter((e): e is Extract<FromWorker, { type: 'part-done' }> => e.type === 'part-done').map((e) => e.number);
const hashDone = (events: FromWorker[]) =>
	events.find((e): e is Extract<FromWorker, { type: 'hash-done' }> => e.type === 'hash-done');
const failed = (events: FromWorker[]) =>
	events.find((e): e is Extract<FromWorker, { type: 'failed' }> => e.type === 'failed');

describe('the part engine', () => {
	it('uploads every part once, four at a time, signing at most 50 per request', async () => {
		const data = bytes(230); // 58 parts of 4 bytes
		const h = harness();
		const engine = new UploadEngine(h.deps);
		expect(await engine.run(job(data, 4))).toBe('done');
		expect([...h.puts].sort((a, b) => a - b)).toEqual(Array.from({ length: 58 }, (_, i) => i + 1));
		expect(h.maxInFlight()).toBe(4);
		expect(h.signCalls.every((c) => c.length >= 1 && c.length <= 50)).toBe(true);
		expect(new Set(h.signCalls.flat()).size).toBe(58);
		expect(h.events.filter((e) => e.type === 'parts-sent')).toHaveLength(1);
		expect(hashDone(h.events)?.sha256).toBe(sha(data));
		// The hasher state is saved every 4 parts (16 bytes here).
		const saved = h.events.filter((e) => e.type === 'hash-state').map((e) => (e as { hashedBytes: number }).hashedBytes);
		expect(saved.slice(0, 3)).toEqual([16, 32, 48]);
		const last = h.events.filter((e) => e.type === 'progress').at(-1) as { sent: number };
		expect(last.sent).toBe(230);
	});

	it('retries a failed part after 1 s and 2 s', async () => {
		const h = harness({ put: (n, _u, attempt) => (n === 2 && attempt <= 2 ? 500 : 200) });
		expect(await new UploadEngine(h.deps).run(job(bytes(40), 16))).toBe('done');
		expect(h.sleeps).toEqual([1000, 2000]);
		expect(doneParts(h.events).sort()).toEqual([1, 2, 3]);
	});

	it('re-signs the batch when an expired URL answers 400 or 403, without spending a retry', async () => {
		const h = harness({
			put: (n, url) => {
				const batch = Number(url.split('/')[4]);
				if (batch === 1 && (n === 2 || n === 3)) return n === 2 ? 403 : 400;
				return 200;
			}
		});
		expect(await new UploadEngine(h.deps).run(job(bytes(64), 16))).toBe('done');
		expect(h.sleeps).toEqual([]);
		expect(h.signCalls.length).toBeGreaterThan(1);
		expect(h.signCalls.slice(1).flat()).toEqual(expect.arrayContaining([2, 3]));
	});

	it('re-signs when an expired URL answers 401 (Backblaze B2), without spending a retry', async () => {
		const h = harness({
			put: (n, url) => {
				const batch = Number(url.split('/')[4]);
				return batch === 1 && n === 2 ? 401 : 200;
			}
		});
		expect(await new UploadEngine(h.deps).run(job(bytes(40), 16))).toBe('done');
		expect(h.sleeps).toEqual([]);
		expect(h.signCalls.slice(1).flat()).toContain(2);
	});

	it('signs again before using a URL that is about to expire', async () => {
		const h = harness({
			// Part 1 takes nearly an hour, so the URLs signed with it for parts 5 and 6 are stale.
			put: (n) => {
				if (n === 1) h.advance(3590_000);
				return 200;
			}
		});
		expect(await new UploadEngine(h.deps).run(job(bytes(16 * 6), 16))).toBe('done');
		expect(h.signCalls).toHaveLength(2);
		expect(h.signCalls[0]).toEqual([1, 2, 3, 4, 5, 6]);
		expect(h.signCalls[1]).toEqual(expect.arrayContaining([5]));
		expect(h.signCalls[1]).not.toContain(1);
		expect(h.puts).toHaveLength(6);
	});

	it('gives up after six retries and says the upload can be resumed', async () => {
		const h = harness({ put: (n) => (n === 1 ? 500 : 200) });
		expect(await new UploadEngine(h.deps).run(job(bytes(20), 16))).toBe('failed');
		expect(h.sleeps).toEqual([...RETRY_DELAYS_MS]);
		expect(failed(h.events)).toMatchObject({ code: 'part_failed', retryable: true });
	});

	it('stops when the server refuses to sign (an expired session), with the server code', async () => {
		const h = harness({ sign: () => ({ ok: false, status: 422, code: 'upload_expired' }) });
		expect(await new UploadEngine(h.deps).run(job(bytes(20), 16))).toBe('failed');
		expect(failed(h.events)).toMatchObject({ code: 'upload_expired', status: 422, retryable: false });
		expect(h.puts).toEqual([]);
	});

	it('retries signing when the API is briefly unavailable', async () => {
		const h = harness({ sign: (_n, call) => (call === 1 ? { ok: false, status: 503, code: 'storage_unavailable' } : null) });
		expect(await new UploadEngine(h.deps).run(job(bytes(20), 16))).toBe('done');
		expect(h.sleeps).toEqual([1000]);
	});

	it('resumes with only the missing parts and the saved hasher state', async () => {
		const data = bytes(40);
		const hasher = await wasmHasher();
		hasher.init();
		hasher.update(data.slice(0, 16));
		const h = harness();
		const result = await new UploadEngine(h.deps).run(
			job(data, 16, { partsDone: [1], hashState: hasher.save(), hashedBytes: 16 })
		);
		expect(result).toBe('done');
		expect([...h.puts].sort()).toEqual([2, 3]);
		expect(hashDone(h.events)?.sha256).toBe(sha(data));
		const first = h.events.find((e) => e.type === 'progress') as { sent: number };
		expect(first.sent).toBeGreaterThanOrEqual(16);
	});

	it('pauses (aborting the parts in flight) and resumes with the rest', async () => {
		let gate: () => void = () => {};
		const held = new Promise<void>((r) => (gate = r));
		const h = harness({ put: async (n) => (n === 1 ? 200 : (await held, 200)) });
		const engine = new UploadEngine(h.deps);
		const finished = engine.run(job(bytes(16 * 5), 16));
		await new Promise((r) => setTimeout(r, 20));
		engine.pause();
		gate();
		await new Promise((r) => setTimeout(r, 20));
		const before = doneParts(h.events);
		expect(before).toEqual([1]);
		engine.resume();
		expect(await finished).toBe('done');
		expect(doneParts(h.events).sort()).toEqual([1, 2, 3, 4, 5]);
		expect(h.sleeps).toEqual([]);
		expect(failed(h.events)).toBeUndefined();
	});

	it('waits while offline without spending retries, then carries on', async () => {
		const h = harness({ onSleep: (_ms, count) => count >= 3 && h.setOnline(true) });
		h.setOnline(false);
		expect(await new UploadEngine(h.deps).run(job(bytes(20), 16))).toBe('done');
		const types = h.events.map((e) => e.type);
		expect(types).toContain('offline');
		expect(types.indexOf('online')).toBeGreaterThan(types.indexOf('offline'));
		// Only the one-second online polls, never the retry schedule's longer waits.
		expect(h.sleeps.every((ms) => ms === 1000)).toBe(true);
	});

	it('shows offline as soon as the page says the connection is lost, with parts still in flight', async () => {
		let release!: () => void;
		const held = new Promise<number>((r) => (release = () => r(200)));
		const h = harness({ put: () => held });
		const engine = new UploadEngine(h.deps);
		const finished = engine.run(job(bytes(20), 16));
		await new Promise((r) => setTimeout(r, 5));
		engine.setOnline(false);
		expect(h.events.map((e) => e.type)).toContain('offline');
		engine.setOnline(true);
		const types = h.events.map((e) => e.type);
		expect(types.indexOf('online')).toBeGreaterThan(types.indexOf('offline'));
		release();
		expect(await finished).toBe('done');
		// Shown once each way.
		expect(h.events.filter((e) => e.type === 'offline')).toHaveLength(1);
		expect(h.events.filter((e) => e.type === 'online')).toHaveLength(1);
	});

	it('offline, then paused, then online, then resumed: finishes, and a later loss shows again (F-4)', async () => {
		let lose: () => void = () => {};
		const h = harness({
			put: async (n) => {
				// Part 3 is sent after the resume: the connection drops once more while it is in flight.
				if (n === 3) lose();
				return 200;
			}
		});
		const engine = new UploadEngine(h.deps);
		const finished = engine.run(job(bytes(16 * 4), 16));
		// The connection drops: the page tells the engine, then the person pauses.
		h.setOnline(false);
		engine.setOnline(false);
		engine.pause();
		await new Promise((r) => setTimeout(r, 10));
		// It comes back while paused: the page now tells paused rows too.
		h.setOnline(true);
		engine.setOnline(true);
		lose = () => {
			lose = () => {};
			engine.setOnline(false);
			queueMicrotask(() => engine.setOnline(true));
		};
		engine.resume();
		expect(await finished).toBe('done');
		const types = h.events.map((e) => e.type);
		// Offline was shown twice: before the pause and again for the second loss.
		expect(types.filter((t) => t === 'offline')).toHaveLength(2);
	});

	it('still uploads when hashing is unavailable (server-side check only)', async () => {
		const h = harness({ hasher: false });
		expect(await new UploadEngine(h.deps).run(job(bytes(20), 16))).toBe('done');
		expect(hashDone(h.events)?.sha256).toBe(null);
	});
});
