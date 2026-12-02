import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
	OFFLINE_NOTICE_MS,
	STABLE_MS,
	WATCHDOG_MS,
	backoffMs,
	dispatchChanges,
	dispatchReset,
	isLiveHealthy,
	onLive,
	startLive,
	type EventSourceLike
} from './connection.svelte';

class FakeES implements EventSourceLike {
	static all: FakeES[] = [];
	listeners = new Map<string, ((e: { data: string; lastEventId: string }) => void)[]>();
	closed = false;
	constructor(public url: string) {
		FakeES.all.push(this);
	}
	addEventListener(type: string, fn: (e: { data: string; lastEventId: string }) => void) {
		this.listeners.set(type, [...(this.listeners.get(type) ?? []), fn]);
	}
	close() {
		this.closed = true;
	}
	emit(type: string, data = '{}', lastEventId = '') {
		for (const fn of this.listeners.get(type) ?? []) fn({ data, lastEventId });
	}
	static last(): FakeES {
		return FakeES.all[FakeES.all.length - 1];
	}
}

function doc() {
	const t = new EventTarget() as EventTarget & { visibilityState: string };
	t.visibilityState = 'visible';
	return t;
}

function setup() {
	const h = { onChanges: vi.fn(), onReset: vi.fn(), onAccess: vi.fn(), onSignedOut: vi.fn() };
	const win = new EventTarget();
	const d = doc();
	const live = startLive(h, {
		EventSource: FakeES,
		win,
		doc: d,
		rand: () => 0.5,
		url: '/api/live'
	});
	return { h, win, d, live };
}

beforeEach(() => {
	FakeES.all = [];
	vi.useFakeTimers();
});
afterEach(() => vi.useRealTimers());

describe('backoffMs', () => {
	it('doubles from 1 s to a 30 s cap', () => {
		expect([0, 1, 2, 3, 4, 5, 6, 9].map((n) => backoffMs(n, () => 0.5))).toEqual([
			1000, 2000, 4000, 8000, 16000, 30000, 30000, 30000
		]);
	});

	it('jitters by at most 20% either way', () => {
		for (let n = 0; n < 8; n++) {
			const base = backoffMs(n, () => 0.5);
			expect(backoffMs(n, () => 0)).toBe(Math.round(base * 0.8));
			expect(backoffMs(n, () => 0.999999)).toBeLessThanOrEqual(Math.round(base * 1.2));
		}
	});
});

describe('startLive', () => {
	it('delivers a batch at its sync and reopens from the last sync cursor', () => {
		const { h, live } = setup();
		const es = FakeES.last();
		expect(es.url).toBe('/api/live');
		expect(live.status).toBe('connecting');
		es.emit('hello', '{"cursor":"h.10"}');
		expect(live.status).toBe('live');
		es.emit('change', '{"t":"comments","p":"p1","s":"v1"}', 'h.10');
		expect(h.onChanges).not.toHaveBeenCalled();
		es.emit('sync', '{}', 'h.12');
		expect(h.onChanges).toHaveBeenCalledWith([{ t: 'comments', p: 'p1', s: 'v1' }]);

		es.emit('error');
		expect(es.closed).toBe(true);
		expect(live.status).toBe('connecting');
		vi.advanceTimersByTime(1000);
		expect(FakeES.last().url).toBe('/api/live?after=h.12');
		live.stop();
	});

	it('reopens from the hello cursor when no sync came (QA-1: nothing missed while down)', () => {
		const { live } = setup();
		const es = FakeES.last();
		es.emit('hello', '{"cursor":"h.7"}');
		es.emit('error');
		vi.advanceTimersByTime(1000);
		expect(FakeES.last().url).toBe('/api/live?after=h.7');
		live.stop();
	});

	it('backs off after repeated errors and resets the backoff once connected', () => {
		const { live } = setup();
		FakeES.last().emit('error');
		vi.advanceTimersByTime(999);
		expect(FakeES.all.length).toBe(1);
		vi.advanceTimersByTime(1);
		expect(FakeES.all.length).toBe(2);
		FakeES.last().emit('error');
		vi.advanceTimersByTime(1999);
		expect(FakeES.all.length).toBe(2);
		vi.advanceTimersByTime(1);
		expect(FakeES.all.length).toBe(3);
		// A connection that drops again at once has not earned a reset (RACE-5): the next wait is 4 s.
		FakeES.last().emit('hello', '{"cursor":"h.1"}');
		FakeES.last().emit('error');
		vi.advanceTimersByTime(3999);
		expect(FakeES.all.length).toBe(3);
		vi.advanceTimersByTime(1);
		expect(FakeES.all.length).toBe(4);
		// One that stayed up long enough starts over at 1 s.
		FakeES.last().emit('hello', '{"cursor":"h.2"}');
		vi.advanceTimersByTime(STABLE_MS);
		FakeES.last().emit('ping');
		FakeES.last().emit('error');
		vi.advanceTimersByTime(1000);
		expect(FakeES.all.length).toBe(5);
		live.stop();
	});

	it('a stream replaced by the 11th tab waits for the tab to be looked at, never loops (RACE-5)', () => {
		const { d, live } = setup();
		const es = FakeES.last();
		es.emit('hello', '{"cursor":"h.1"}');
		es.emit('replaced');
		es.emit('error');
		expect(es.closed).toBe(true);
		vi.advanceTimersByTime(120_000);
		expect(FakeES.all.length).toBe(1);
		// Looked at again: it reconnects once.
		d.dispatchEvent(new Event('visibilitychange'));
		expect(FakeES.all.length).toBe(2);
		live.stop();
	});

	it('the watchdog reopens after 45 s of silence; pings keep it quiet', () => {
		const { live } = setup();
		FakeES.last().emit('hello', '{"cursor":"h.1"}');
		vi.advanceTimersByTime(WATCHDOG_MS - 1000);
		FakeES.last().emit('ping');
		vi.advanceTimersByTime(WATCHDOG_MS - 1000);
		expect(FakeES.all.length).toBe(1);
		vi.advanceTimersByTime(1000);
		expect(FakeES.all.length).toBe(2);
		expect(FakeES.all[0].closed).toBe(true);
		live.stop();
	});

	it('reopens at once when the network comes back or the tab becomes visible', () => {
		const { win, d, live } = setup();
		FakeES.last().emit('error');
		expect(FakeES.all.length).toBe(1);
		win.dispatchEvent(new Event('online'));
		expect(FakeES.all.length).toBe(2);
		FakeES.last().emit('error');
		d.dispatchEvent(new Event('visibilitychange'));
		expect(FakeES.all.length).toBe(3);
		// Visible again while healthy and recently heard from: no needless reopen.
		FakeES.last().emit('hello', '{"cursor":"h.1"}');
		d.dispatchEvent(new Event('visibilitychange'));
		expect(FakeES.all.length).toBe(3);
		live.stop();
	});

	it('reset, access and signed_out reach their handlers', () => {
		const { h, live } = setup();
		const es = FakeES.last();
		es.emit('hello', '{"cursor":"h.1"}');
		es.emit('change', '{"t":"comments","p":"p1","s":null}', 'h.1');
		es.emit('reset', '{}', 'h.40');
		expect(h.onReset).toHaveBeenCalledTimes(1);
		es.emit('sync', '{}', 'h.41');
		expect(h.onChanges).not.toHaveBeenCalled();
		es.emit('access');
		expect(h.onAccess).toHaveBeenCalledTimes(1);
		es.emit('signed_out');
		expect(h.onSignedOut).toHaveBeenCalledTimes(1);
		expect(es.closed).toBe(true);
		vi.advanceTimersByTime(120_000);
		expect(FakeES.all.length).toBe(1);
		live.stop();
	});

	it('turns offline after 30 s without a connection, and live again when back', () => {
		const { live } = setup();
		FakeES.last().emit('hello', '{"cursor":"h.1"}');
		expect(isLiveHealthy()).toBe(true);
		FakeES.last().emit('error');
		vi.advanceTimersByTime(OFFLINE_NOTICE_MS - 1);
		expect(live.status).toBe('connecting');
		expect(isLiveHealthy()).toBe(true);
		// Keep failing.
		for (const es of FakeES.all) if (!es.closed) es.emit('error');
		vi.advanceTimersByTime(1);
		expect(live.status).toBe('offline');
		expect(isLiveHealthy()).toBe(false);
		vi.advanceTimersByTime(60_000);
		FakeES.last().emit('hello', '{"cursor":"h.1"}');
		expect(live.status).toBe('live');
		live.stop();
		expect(isLiveHealthy()).toBe(false);
	});
});

describe('onLive', () => {
	it('calls a store with the changes of its topics only, until it unsubscribes', () => {
		const fn = vi.fn();
		const off = onLive(['comments', 'review'], fn);
		dispatchChanges([
			{ t: 'comments', p: 'a', s: 'v' },
			{ t: 'planning', p: 'a', s: null }
		]);
		expect(fn).toHaveBeenCalledWith([{ t: 'comments', p: 'a', s: 'v' }], false);
		dispatchChanges([{ t: 'planning', p: 'a', s: null }]);
		expect(fn).toHaveBeenCalledTimes(1);
		dispatchReset();
		expect(fn).toHaveBeenLastCalledWith([], true);
		off();
		dispatchChanges([{ t: 'review', p: 'a', s: null }]);
		dispatchReset();
		expect(fn).toHaveBeenCalledTimes(2);
	});
});
