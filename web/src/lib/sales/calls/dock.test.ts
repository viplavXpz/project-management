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

type Fake = {
	stop: ReturnType<typeof vi.fn<() => void>>;
	registered: (on: boolean) => void;
	incoming: (sid: string) => void;
};

/** A softphone start that hands back its guarded callbacks ("registered", "incoming"). */
function starter(log: string[], name: string, gate?: Promise<void>) {
	return async (live: Live): Promise<Fake> => {
		const registered = live((on: boolean) => log.push(`${name}:${on}`));
		const incoming = live((sid: string) => log.push(`${name}:ring ${sid}`));
		if (gate) await gate;
		return { stop: vi.fn<() => void>(), registered, incoming };
	};
}

describe('one softphone registration at a time; events only from the current one (R46)', () => {
	it("drops every event of a stopped softphone (a late registered or an incoming call)", async () => {
		const log: string[] = [];
		const r = new Registrar<Fake>();
		await r.open(starter(log, 'first'));
		const first = r.phone!;
		r.answered();
		r.stop();
		expect(first.stop).toHaveBeenCalledTimes(1);
		await r.open(starter(log, 'second'));
		first.registered(true); // the stopped one's late "registered"
		first.incoming('in-1'); // and a call ringing the stopped one
		r.phone!.registered(true);
		r.phone!.incoming('in-2');
		expect(log).toEqual(['second:true', 'second:ring in-2']);
	});

	it('after stop() alone nothing of the old softphone reaches the dock', async () => {
		const log: string[] = [];
		const r = new Registrar<Fake>();
		await r.open(starter(log, 'only'));
		const old = r.phone!;
		r.stop();
		old.registered(true);
		old.incoming('in-1');
		expect(log).toEqual([]);
		expect(r.phone).toBeNull();
	});

	it('a start that answers after a newer one is stopped at once and never becomes the phone', async () => {
		let open: () => void = () => {};
		const gate = new Promise<void>((res) => (open = res));
		const r = new Registrar<Fake>();
		const log: string[] = [];
		const older = r.open(starter(log, 'old', gate));
		await r.open(starter(log, 'new'));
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

	it('stops waiting after the deadline and says it timed out (once); an answer before it says nothing', async () => {
		const waits: boolean[] = [];
		const timeouts = vi.fn();
		const r = new Registrar<Fake>((w) => waits.push(w), REGISTER_DEADLINE_MS, timeouts);
		await r.open(starter([], 'silent')); // registers, then never answers
		await vi.advanceTimersByTimeAsync(REGISTER_DEADLINE_MS - 1);
		expect(r.waiting).toBe(true);
		await vi.advanceTimersByTimeAsync(1);
		expect(r.waiting).toBe(false);
		expect(timeouts).toHaveBeenCalledTimes(1);
		expect(waits).toEqual([true, false]);

		const t2 = vi.fn();
		const r2 = new Registrar<Fake>(() => {}, REGISTER_DEADLINE_MS, t2);
		await r2.open(starter([], 'quick'));
		r2.answered();
		await vi.advanceTimersByTimeAsync(REGISTER_DEADLINE_MS * 2);
		expect(t2).not.toHaveBeenCalled();
	});

	it('a start that never settles (the SDK never loads) also stops waiting at the deadline', async () => {
		const timeouts = vi.fn();
		const r = new Registrar<Fake>(() => {}, REGISTER_DEADLINE_MS, timeouts);
		void r.open(() => new Promise<Fake>(() => {}));
		expect(r.waiting).toBe(true);
		await vi.advanceTimersByTimeAsync(REGISTER_DEADLINE_MS);
		expect(r.waiting).toBe(false);
		expect(timeouts).toHaveBeenCalledTimes(1);
	});

	it("an older registration's deadline is ignored once a newer one has started (no stop between)", async () => {
		const timeouts = vi.fn();
		const r = new Registrar<Fake>(() => {}, REGISTER_DEADLINE_MS, timeouts);
		await r.open(starter([], 'a')); // its deadline at 12 s
		await vi.advanceTimersByTimeAsync(6_000);
		await r.open(starter([], 'b')); // its deadline at 18 s
		await vi.advanceTimersByTimeAsync(6_500); // 12.5 s: the first deadline has fired
		expect(r.waiting).toBe(true);
		expect(timeouts).not.toHaveBeenCalled();
		await vi.advanceTimersByTimeAsync(5_500); // 18 s
		expect(r.waiting).toBe(false);
		expect(timeouts).toHaveBeenCalledTimes(1);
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


describe('a phone server that cannot be reached', () => {
	it('ends offline with a problem and lets nothing reach the page as an unhandled rejection', async () => {
		const { startSoftphone, isPhoneTransportError } = await import('./sdk');
		expect(isPhoneTransportError(new Error('WebSocket closed wss://fake-voip.invalid:443/wss (code: 0)'))).toBe(true);
		expect(isPhoneTransportError(new Error('something else'))).toBe(false);
		const listeners: Record<string, (ev: unknown) => void> = {};
		vi.stubGlobal('window', {
			exotelSDK: {
				ExotelWebClient: class {
					async initWebrtc() {
						throw new Error('WebSocket closed wss://fake-voip.invalid:443/wss (code: 0)');
					}
					DoRegister() {
						return true;
					}
					UnRegister() {}
					getCall() {
						return null;
					}
				}
			},
			addEventListener: (n: string, fn: (ev: unknown) => void) => (listeners[n] = fn)
		});
		const seen: unknown[] = [];
		const on = {
			registered: (v: boolean) => seen.push(['registered', v]),
			incoming: () => {},
			connected: () => {},
			ended: () => {},
			problem: (m: string | null) => seen.push(['problem', m])
		};
		const login = { user_name: 'u', auth_user: 'u', sip_domain: 'd', wss_host: 'fake-voip.invalid', display_name: 'u', secret: 's', port: '443', security: 'wss' };
		const soft = await startSoftphone(login as never, on);
		expect(seen).toEqual([['problem', 'Phone connection lost. Reconnecting.'], ['registered', false]]);
		// A rejection the SDK leaves unhandled later: taken, and said the same way.
		let prevented = false;
		listeners.unhandledrejection({ reason: new Error('WebSocket closed wss://x (code: 0)'), preventDefault: () => (prevented = true) });
		expect(prevented).toBe(true);
		// Any other rejection is not ours.
		prevented = false;
		listeners.unhandledrejection({ reason: new Error('boom'), preventDefault: () => (prevented = true) });
		expect(prevented).toBe(false);
		soft.stop();
		vi.unstubAllGlobals();
	});
});
