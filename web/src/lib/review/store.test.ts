import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { LIVE_POLL_MS, POLL_MS, createPoller, createReadOrder, mergePage, type Row } from './store-core';

const row = (id: string, body: string, number?: number): Row => ({ id, body, number }) as unknown as Row;

describe('store_merges_pages_and_tombstones', () => {
	it('replaces the list on a full page', () => {
		const next = mergePage([row('a', 'A'), row('b', 'B')], { comments: [row('c', 'C')], removed: [], full: true });
		expect(next.map((r) => r.id)).toEqual(['c']);
	});

	it('updates, adds and removes on a changes page, keeping order', () => {
		const current = [row('a', 'A', 1), row('b', 'B', 2), row('d', 'D')];
		const next = mergePage(current, {
			comments: [row('b', 'B2', 2), row('e', 'E')],
			removed: ['d', 'zz'],
			full: false
		});
		expect(next.map((r) => [r.id, (r as unknown as { body: string }).body])).toEqual([
			['a', 'A'],
			['b', 'B2'],
			['e', 'E']
		]);
	});

	it('is idempotent: the same page twice changes nothing more', () => {
		const page = { comments: [row('b', 'B2')], removed: ['a'], full: false };
		const once = mergePage([row('a', 'A'), row('b', 'B')], page);
		expect(mergePage(once, page)).toEqual(once);
	});
});

describe('store_ignores_answers_overtaken_by_a_newer_read (STUDIO-11)', () => {
	it('drops an older read that arrives after a newer one, so it cannot take a new comment away', () => {
		const order = createReadOrder();
		const older = order.start();
		const newer = order.start();
		expect(order.accept(newer)).toBe(true);
		expect(order.accept(older)).toBe(false);
		expect(order.accept(order.start())).toBe(true);
	});

	it('keeps answers that arrive in order', () => {
		const order = createReadOrder();
		const [a, b] = [order.start(), order.start()];
		expect([order.accept(a), order.accept(b)]).toEqual([true, true]);
	});
});

describe('store_polls_only_when_visible', () => {
	beforeEach(() => vi.useFakeTimers());
	afterEach(() => vi.useRealTimers());

	it('polls every 20 s while visible, not while hidden, and at once on focus', () => {
		let visible = true;
		const target = new EventTarget();
		const tick = vi.fn();
		const stop = createPoller({ tick, visible: () => visible, target });
		expect(POLL_MS).toBe(20_000);
		vi.advanceTimersByTime(20_000);
		expect(tick).toHaveBeenCalledTimes(1);
		visible = false;
		vi.advanceTimersByTime(60_000);
		expect(tick).toHaveBeenCalledTimes(1);
		visible = true;
		target.dispatchEvent(new Event('focus'));
		expect(tick).toHaveBeenCalledTimes(2);
		target.dispatchEvent(new Event('visibilitychange'));
		expect(tick).toHaveBeenCalledTimes(3);
		stop();
		vi.advanceTimersByTime(60_000);
		target.dispatchEvent(new Event('focus'));
		expect(tick).toHaveBeenCalledTimes(3);
	});

	it('poller_slows_when_live_and_speeds_up_when_offline', () => {
		let live = true;
		const target = new EventTarget();
		const tick = vi.fn();
		const stop = createPoller({ tick, visible: () => true, target, live: () => live });
		expect(LIVE_POLL_MS).toBe(300_000);
		vi.advanceTimersByTime(POLL_MS * 2);
		expect(tick).not.toHaveBeenCalled();
		vi.advanceTimersByTime(LIVE_POLL_MS - POLL_MS * 2);
		expect(tick).toHaveBeenCalledTimes(1);
		// Live has been down for 30 s: back to every 20 s.
		live = false;
		vi.advanceTimersByTime(POLL_MS);
		expect(tick).toHaveBeenCalledTimes(2);
		vi.advanceTimersByTime(POLL_MS);
		expect(tick).toHaveBeenCalledTimes(3);
		stop();
	});

	it('a live hint wakes the poller at once, while visible', () => {
		let wake: () => void = () => {};
		let visible = true;
		const unsubscribe = vi.fn();
		const tick = vi.fn();
		const stop = createPoller({
			tick,
			visible: () => visible,
			target: new EventTarget(),
			live: () => true,
			wake: (fn) => {
				wake = fn;
				return unsubscribe;
			}
		});
		wake();
		expect(tick).toHaveBeenCalledTimes(1);
		visible = false;
		wake();
		expect(tick).toHaveBeenCalledTimes(1);
		stop();
		expect(unsubscribe).toHaveBeenCalled();
	});

	it('ignores focus while hidden', () => {
		const target = new EventTarget();
		const tick = vi.fn();
		const stop = createPoller({ tick, visible: () => false, target });
		target.dispatchEvent(new Event('focus'));
		expect(tick).not.toHaveBeenCalled();
		stop();
	});
});
