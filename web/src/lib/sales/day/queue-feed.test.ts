import { describe, expect, it, vi } from 'vitest';
vi.mock('$app/env', () => ({ browser: true, dev: false, building: false, version: 't' }));
import { finished, heldUntil, position } from './calling-queue';
import { QueueFeed, type FeedDeps } from './queue-feed.svelte';

const item = (id: string) => ({ person_id: id, name: `Name ${id}`, company_name: null });
const today = (ids: string[], done: string[] = []) => ({
	sections: [{ key: 'fresh', label: 'Fresh', total: ids.length, items: ids.map(item) }],
	done_today: done.map(item)
});

function feed(answers: (ReturnType<typeof today> | null | Error)[]) {
	let hint: () => void = () => {};
	const stop = vi.fn();
	const deps: FeedDeps = {
		read: vi.fn(async () => {
			const a = answers.shift();
			if (a instanceof Error) throw a;
			return a ?? null;
		}),
		listen: vi.fn((fn) => {
			hint = fn;
			return stop;
		})
	};
	return { f: new QueueFeed(deps), deps, hint: () => hint(), stop };
}

describe("the calling layout's queue feed", () => {
	it('reads Today on start and again on each hint, and stops listening when asked', async () => {
		const { f, deps, hint, stop } = feed([today(['a', 'b', 'c']), today(['a', 'c'])]);
		const off = f.start();
		await vi.waitFor(() => expect(f.ready).toBe(true));
		expect(f.rows.map((r) => r.id)).toEqual(['a', 'b', 'c']);
		hint();
		await vi.waitFor(() => expect(f.rows.map((r) => r.id)).toEqual(['a', 'c']));
		expect(deps.read).toHaveBeenCalledTimes(2);
		off();
		expect(stop).toHaveBeenCalled();
	});

	it('a preview reads once and never listens (R15)', async () => {
		const { f, deps } = feed([today(['a'])]);
		f.start({ preview: true });
		await vi.waitFor(() => expect(f.ready).toBe(true));
		expect(deps.listen).not.toHaveBeenCalled();
	});

	it('a failed read keeps what is shown', async () => {
		const { f } = feed([today(['a', 'b']), new Error('offline'), null]);
		await f.load();
		await f.load();
		expect(f.failed).toBe(true);
		expect(f.rows.map((r) => r.id)).toEqual(['a', 'b']);
		await f.load();
		expect(f.rows.map((r) => r.id)).toEqual(['a', 'b']);
	});

	it('an older answer never replaces a newer one', async () => {
		let first: (v: ReturnType<typeof today>) => void = () => {};
		const reads = [
			new Promise<ReturnType<typeof today>>((r) => (first = r)),
			Promise.resolve(today(['new']))
		];
		const f = new QueueFeed({ read: () => reads.shift()!, listen: () => () => {} });
		const a = f.load();
		const b = f.load();
		await b;
		first(today(['old']));
		await a;
		expect(f.rows.map((r) => r.id)).toEqual(['new']);
	});

	it('Save and next ticks the lead at once and gives the next one not done; null after the last', async () => {
		const { f } = feed([today(['a', 'b', 'c']), today(['a', 'c'], ['b']), today(['a', 'c'], ['a', 'b']), today([], ['a', 'b', 'c'])]);
		await f.load();
		expect((await f.nextAfter('b'))?.id).toBe('c');
		expect(f.rows.map((r) => [r.id, r.done])).toEqual([
			['a', false],
			['b', true],
			['c', false]
		]);
		expect((await f.nextAfter('a'))?.id).toBe('c');
		expect(await f.nextAfter('c')).toBeNull();
		// Saved here, so kept (ticked) though Today lists nobody now.
		expect(f.rows.map((r) => [r.id, r.done])).toEqual([
			['a', true],
			['b', true],
			['c', true]
		]);
	});

	it('Save and next on a lead no longer in the list goes to the first lead not done', async () => {
		const { f } = feed([today(['a', 'b', 'c', 'd'], ['a']), today(['a', 'b', 'd'], ['a']), today(['a', 'b', 'd'], ['a'])]);
		await f.load();
		await f.load();
		expect((await f.nextAfter('c'))?.id).toBe('b');
	});

	it('a lead saved here comes back in its place, ticked, even when a read during its save had dropped it; Save and next goes on from there', async () => {
		// Today's hint after the save lands before Save and next marks the lead (the outcome by
		// hand moved it out of Today). 'a' is not done: Save and next must not go back to it.
		const { f } = feed([today(['a', 'b', 'c']), today(['a', 'c']), today(['a', 'c'])]);
		await f.load();
		f.saving('b');
		await f.load();
		expect(f.rows.map((r) => r.id)).toEqual(['a', 'c']);
		expect((await f.nextAfter('b'))?.id).toBe('c');
		expect(f.rows.map((r) => [r.id, r.done])).toEqual([
			['a', false],
			['b', true],
			['c', false]
		]);
	});

	it("the open lead no longer listed (a queue link opened the next day): today's list, the lead gone, next the first not done", async () => {
		const { f } = feed([today(['a', 'b'], ['a']), today(['c', 'd'])]);
		await f.load();
		await f.load(); // the next day: yesterday's leads and ticks are not today's
		expect(f.rows.map((r) => [r.id, r.done])).toEqual([
			['c', false],
			['d', false]
		]);
		expect(position(f.rows, 'a')).toMatchObject({ index: 0, total: 2, next: { id: 'c' } });
	});

	it('a call-back saved this morning for 16:00 is held until 15:50, offered then, and passed by once called (round 2, 24 Dec)', async () => {
		vi.useFakeTimers();
		try {
			// 10:10 in India. The call-back is for 16:00 (10:30 UTC); it comes up at 15:50 (10:20 UTC).
			vi.setSystemTime(Date.parse('2026-12-23T04:40:00Z'));
			const up = '2026-12-23T10:20:00Z';
			const timed = (cb: object) => ({ sections: [{ key: 'timed', label: 'Timed', total: 1, items: [cb] }, { key: 'fresh', label: 'Fresh', total: 2, items: [item('a'), item('c')] }], done_today: [item('b')] });
			const held = timed({ ...item('b'), worked: false, listed_since: up, calls_from: up });
			const open = timed({ ...item('b'), worked: false, listed_since: up, calls_from: null });
			const called = timed({ ...item('b'), worked: true, listed_since: up, calls_from: null });
			const { f } = feed([today(['a', 'b', 'c']), held as never, held as never, held as never, open as never, called as never]);
			f.start();
			await vi.waitFor(() => expect(f.ready).toBe(true));
			// 'b' is saved as a call-back for 16:00: not ticked, but held, so not offered at 10:10.
			expect((await f.nextAfter('b'))?.id).toBe('c');
			expect(f.rows.find((r) => r.id === 'b')).toMatchObject({ done: false, held: true });
			expect((await f.nextAfter('c'))?.id).toBe('a');
			expect(await f.nextAfter('a')).toBeNull();
			expect(finished(f.rows, 'a')).toBe(true);
			expect(heldUntil(f.rows, 'a')).toBe(up);
			// At 15:50 the wake reads Today again: offered now.
			await vi.advanceTimersByTimeAsync(Date.parse(up) - Date.now() + 3_000);
			expect(f.rows.find((r) => r.id === 'b')?.held).toBeFalsy();
			expect(position(f.rows, 'a').next?.id).toBe('b');
			// Called at 16:02: passed by, and that was the last one.
			vi.setSystemTime(Date.parse('2026-12-23T10:32:00Z'));
			expect(await f.nextAfter('b')).toBeNull();
			expect(finished(f.rows, 'b')).toBe(true);
			expect(heldUntil(f.rows, 'b')).toBeNull();
		} finally {
			vi.useRealTimers();
		}
	});

	it('a lead a colleague now covers (or called while covering) leaves the column at the next read', async () => {
		const { f, hint } = feed([today(['a', 'b', 'c']), today(['a', 'c'])]);
		f.start();
		await vi.waitFor(() => expect(f.rows).toHaveLength(3));
		hint();
		await vi.waitFor(() => expect(f.rows.map((r) => r.id)).toEqual(['a', 'c']));
		expect(position(f.rows, 'a').next?.id).toBe('c');
	});
});


describe('leads held for their calling hours', () => {
	it('are read again when the first one may be called, and not after the feed stops', async () => {
		vi.useFakeTimers();
		try {
			const now = Date.parse('2026-12-23T06:00:00Z');
			vi.setSystemTime(now);
			const from = '2026-12-23T06:10:00Z';
			const heldDay = { sections: [{ key: 'fresh', label: 'Fresh', total: 2, items: [item('a'), { ...item('b'), calls_from: from }] }], done_today: [] };
			const { f, deps } = feed([heldDay as never, today(['a', 'b']), today(['a', 'b'])]);
			const off = f.start();
			await vi.waitFor(() => expect(f.ready).toBe(true));
			expect(f.rows.find((r) => r.id === 'b')?.held).toBe(true);
			expect(deps.read).toHaveBeenCalledTimes(1);
			await vi.advanceTimersByTimeAsync(10 * 60_000 + 3_000);
			expect(deps.read).toHaveBeenCalledTimes(2);
			expect(f.rows.find((r) => r.id === 'b')?.held).toBeFalsy();
			off();
			await vi.advanceTimersByTimeAsync(24 * 3_600_000);
			expect(deps.read).toHaveBeenCalledTimes(2);
		} finally {
			vi.useRealTimers();
		}
	});

	it('a preview sets no wake (it reads once)', async () => {
		vi.useFakeTimers();
		try {
			vi.setSystemTime(Date.parse('2026-12-23T06:00:00Z'));
			const heldDay = { sections: [{ key: 'fresh', label: 'Fresh', total: 1, items: [{ ...item('b'), calls_from: '2026-12-23T06:10:00Z' }] }], done_today: [] };
			const { f, deps } = feed([heldDay as never]);
			f.start({ preview: true });
			await vi.waitFor(() => expect(f.ready).toBe(true));
			await vi.advanceTimersByTimeAsync(3_600_000);
			expect(deps.read).toHaveBeenCalledTimes(1);
		} finally {
			vi.useRealTimers();
		}
	});
});
