import { afterEach, describe, expect, it, vi } from 'vitest';
import { earliest, nextCrossing, watchClock, type ClockPlaces } from './clock';
import { atNow, firstPerson } from './today';

afterEach(() => vi.useRealTimers());

function places(): ClockPlaces & { win: EventTarget; doc: EventTarget & { visibilityState: string } } {
	const doc = Object.assign(new EventTarget(), { visibilityState: 'visible' });
	return { win: new EventTarget(), doc };
}

// 03:20 UTC on 23 Dec: 08:50 in India. The held lead may be called from 03:30 UTC (09:00 there).
const T = Date.parse('2026-12-23T03:20:00Z');
const FROM = '2026-12-23T03:30:00Z';
const listed = { target: 5, sections: [{ total: 1, items: [{ person_id: 'held', calls_from: FROM }] }] };

describe("Today's clock", () => {
	it('a laptop opened after the wake (its timer never ran) shows the lead callable on focus', () => {
		vi.useFakeTimers();
		vi.setSystemTime(T);
		const p = places();
		let first: string | null = firstPerson(listed, atNow('2026-12-23'));
		const reads: boolean[] = [];
		const stop = watchClock((passed) => {
			reads.push(passed);
			first = firstPerson(listed, atNow('2026-12-23'));
		}, Date.parse(FROM), p);
		expect(first).toBeNull();
		// Asleep past 09:00 there: no timer has fired. Then the window is focused at 09:20.
		vi.setSystemTime(Date.parse('2026-12-23T03:50:00Z'));
		p.win.dispatchEvent(new Event('focus'));
		expect(first).toBe('held');
		expect(reads).toEqual([true]);
		stop();
	});

	it('ticks once a minute and when the tab is shown again, and stops when asked', () => {
		vi.useFakeTimers();
		vi.setSystemTime(T);
		const p = places();
		const tick = vi.fn();
		const stop = watchClock(tick, null, p);
		vi.advanceTimersByTime(60_000);
		expect(tick).toHaveBeenCalledTimes(1);
		expect(tick).toHaveBeenLastCalledWith(false);
		p.doc.visibilityState = 'hidden';
		p.doc.dispatchEvent(new Event('visibilitychange'));
		expect(tick).toHaveBeenCalledTimes(1);
		p.doc.visibilityState = 'visible';
		p.doc.dispatchEvent(new Event('visibilitychange'));
		expect(tick).toHaveBeenCalledTimes(2);
		stop();
		vi.advanceTimersByTime(10 * 60_000);
		p.win.dispatchEvent(new Event('focus'));
		expect(tick).toHaveBeenCalledTimes(2);
	});

	it('wakes just after the due moment', () => {
		vi.useFakeTimers();
		vi.setSystemTime(T);
		const tick = vi.fn();
		const stop = watchClock(tick, T + 30_000, places());
		vi.advanceTimersByTime(32_500);
		expect(tick).toHaveBeenCalledWith(true);
		stop();
	});

	it("knows when a callable lead's clock reaches 19:00", () => {
		const at = { day: '2026-12-23', now: T };
		const rows = [
			{ local_time: '18:40' },
			{ local_time: '18:55', replied_on: 'email' },
			{ local_time: '12:00' },
			{ local_time: '19:30' },
			{ local_time: '18:50', done: true },
			{ local_time: null }
		];
		expect(nextCrossing(rows, T, at)).toBe(T + 20 * 60_000);
		expect(nextCrossing([{ local_time: '20:00' }], T, at)).toBeNull();
		expect(earliest(FROM, T + 20 * 60_000)).toBe(Date.parse(FROM));
		expect(earliest(null, null)).toBeNull();
		expect(earliest('nonsense', 5)).toBe(5);
	});
});
