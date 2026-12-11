import { describe, expect, it, vi } from 'vitest';
vi.mock('$app/env', () => ({ browser: true, dev: false, building: false, version: 't' }));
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

	it('a lead saved here comes back in its place, ticked, even when a read had dropped it just before', async () => {
		// Today's hint after the save lands before Save and next marks the lead (the outcome by
		// hand moved it out of Today).
		const { f } = feed([today(['a', 'b', 'c'], ['a']), today(['a', 'c'], ['a']), today(['a', 'c'], ['a'])]);
		await f.load();
		await f.load();
		expect(f.rows.map((r) => r.id)).toEqual(['a', 'c']);
		expect((await f.nextAfter('b'))?.id).toBe('c');
		expect(f.rows.map((r) => [r.id, r.done])).toEqual([
			['a', true],
			['b', true],
			['c', false]
		]);
	});
});
