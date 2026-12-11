import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Registrar, reannounceReady, REGISTER_DEADLINE_MS, watchHolder, type Live } from './dock';

describe('who holds the phone, for a tab waiting for the lock', () => {
	beforeEach(() => vi.useFakeTimers());
	afterEach(() => vi.useRealTimers());

	it('asks again until another tab holds it (two tabs electing at once), then stops asking', async () => {
		const answers = [[], [], [{ name: 'xp-sales-phone' }]];
		const query = vi.fn(async () => ({ held: answers.shift() ?? [] }));
		const seen: boolean[] = [];
		watchHolder({ query, name: 'xp-sales-phone', waiting: () => true, onHolder: (h) => seen.push(h), every: 500 });
		await vi.advanceTimersByTimeAsync(0);
		expect(seen).toEqual([false]);
		await vi.advanceTimersByTimeAsync(500);
		await vi.advanceTimersByTimeAsync(500);
		expect(seen).toEqual([false, false, true]);
		await vi.advanceTimersByTimeAsync(5000);
		expect(query).toHaveBeenCalledTimes(3);
	});

	it('another lock of another name is not the phone', async () => {
		const seen: boolean[] = [];
		watchHolder({ query: async () => ({ held: [{ name: 'other' }] }), name: 'xp-sales-phone', waiting: () => true, onHolder: (h) => seen.push(h) });
		await vi.advanceTimersByTimeAsync(0);
		expect(seen).toEqual([false]);
	});

	it('stops asking once this tab is the phone, or when stopped', async () => {
		let waiting = true;
		const query = vi.fn(async () => ({ held: [] }));
		watchHolder({ query, name: 'p', waiting: () => waiting, onHolder: () => {}, every: 500 });
		await vi.advanceTimersByTimeAsync(0);
		waiting = false;
		await vi.advanceTimersByTimeAsync(3000);
		expect(query).toHaveBeenCalledTimes(1);

		const q2 = vi.fn(async () => ({ held: [] }));
		const stop = watchHolder({ query: q2, name: 'p', waiting: () => true, onHolder: () => {}, every: 500 });
		await vi.advanceTimersByTimeAsync(0);
		stop();
		await vi.advanceTimersByTimeAsync(3000);
		expect(q2).toHaveBeenCalledTimes(1);
	});

	it('without a way to ask, says another tab holds it at once (as before)', () => {
		const seen: boolean[] = [];
		watchHolder({ name: 'p', waiting: () => true, onHolder: (h) => seen.push(h) });
		expect(seen).toEqual([true]);
	});
});

type Fake = { stop: ReturnType<typeof vi.fn<() => void>>; registered: (on: boolean) => void };

/** A softphone start that hands back the guarded "registered" callback. */
function starter(log: string[], name: string, gate?: Promise<void>) {
	return async (live: Live): Promise<Fake> => {
		const registered = live((on: boolean) => log.push(`${name}:${on}`));
		if (gate) await gate;
		return { stop: vi.fn<() => void>(), registered };
	};
}

describe('one softphone registration at a time', () => {
	it("ignores the stopped softphone's late events after Reconnect", async () => {
		const log: string[] = [];
		const r = new Registrar<Fake>();
		await r.open(starter(log, 'first'));
		const first = r.phone!;
		r.answered();
		expect(r.reconnect(starter(log, 'second'))).toBe(true);
		expect(first.stop).toHaveBeenCalled();
		await vi.waitFor(() => expect(r.phone).not.toBe(first));
		first.registered(false); // the old one's late "unregistered"
		r.phone!.registered(true);
		expect(log).toEqual(['second:true']);
	});

	it('Reconnect does nothing while a registration is under way', async () => {
		const waits: boolean[] = [];
		const r = new Registrar<Fake>((w) => waits.push(w));
		const start = vi.fn(starter([], 'a'));
		await r.open(start);
		expect(r.waiting).toBe(true);
		expect(r.reconnect(start)).toBe(false);
		expect(start).toHaveBeenCalledTimes(1);
		r.answered();
		expect(r.waiting).toBe(false);
		expect(r.reconnect(start)).toBe(true);
		expect(waits).toEqual([true, false, true]);
	});

	it('a start that answers after a newer one is stopped at once and never becomes the phone', async () => {
		let open: () => void = () => {};
		const gate = new Promise<void>((res) => (open = res));
		const r = new Registrar<Fake>();
		const older = r.open(starter([], 'old', gate));
		r.stop();
		await r.open(starter([], 'new'));
		const current = r.phone;
		open();
		await older;
		expect(r.phone).toBe(current);
	});

	it('a failed start ends the wait', async () => {
		const r = new Registrar<Fake>();
		await expect(
			r.open(async () => {
				throw new Error('sdk');
			})
		).rejects.toThrow('sdk');
		expect(r.waiting).toBe(false);
		expect(r.phone).toBeNull();
	});
});

describe('a registration that never answers (N1)', () => {
	beforeEach(() => vi.useFakeTimers());
	afterEach(() => vi.useRealTimers());

	it('stops waiting after the deadline, so Reconnect works again', async () => {
		const waits: boolean[] = [];
		const r = new Registrar<Fake>((w) => waits.push(w));
		const start = vi.fn(starter([], 'silent')); // registers, then never answers
		await r.open(start);
		expect(r.waiting).toBe(true);
		expect(r.reconnect(start)).toBe(false);
		await vi.advanceTimersByTimeAsync(REGISTER_DEADLINE_MS - 1);
		expect(r.waiting).toBe(true);
		await vi.advanceTimersByTimeAsync(1);
		expect(r.waiting).toBe(false);
		expect(r.reconnect(start)).toBe(true);
		expect(start).toHaveBeenCalledTimes(2);
		expect(waits).toEqual([true, false, true]);
	});

	it('a start that never settles (the SDK never loads) also stops waiting at the deadline', async () => {
		const r = new Registrar<Fake>();
		void r.open(() => new Promise<Fake>(() => {}));
		expect(r.waiting).toBe(true);
		await vi.advanceTimersByTimeAsync(REGISTER_DEADLINE_MS);
		expect(r.waiting).toBe(false);
	});

	it("an old registration's deadline never ends a newer one's wait", async () => {
		const r = new Registrar<Fake>();
		await r.open(starter([], 'a'));
		await vi.advanceTimersByTimeAsync(REGISTER_DEADLINE_MS - 100);
		r.stop();
		await r.open(starter([], 'b'));
		await vi.advanceTimersByTimeAsync(200);
		expect(r.waiting).toBe(true);
	});
});

describe('a Call refused "not ready" while the phone says Ready', () => {
	it('tells the server again at once (a lost or timed-out ready)', () => {
		expect(reannounceReady('calling_off', 'ready')).toBe(true);
		expect(reannounceReady('calling_off', 'other_tab')).toBe(true);
		expect(reannounceReady('calling_off', 'offline')).toBe(false);
		expect(reannounceReady('do_not_contact', 'ready')).toBe(false);
		expect(reannounceReady(undefined, 'ready')).toBe(false);
	});
});

