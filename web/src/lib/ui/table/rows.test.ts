import { describe, expect, it } from 'vitest';
import { type Page, Rows, dedupe } from './rows.svelte';

type R = { id: string; name: string };
const row = (id: string, name = id): R => ({ id, name });

/** A fake server: `answers` by `${query}|${cursor}`; each can be held back with `hold` and released. */
function fake(pages: Record<string, Page<R> | Error>) {
	const calls: string[] = [];
	const held = new Map<string, () => void>();
	const hold = new Set<string>();
	const fetchPage = async (query: string, cursor: string | null) => {
		const key = `${query}|${cursor ?? ''}`;
		calls.push(key);
		if (hold.has(key)) await new Promise<void>((r) => held.set(key, r));
		const a = pages[key];
		if (!a) throw new Error('no page ' + key);
		if (a instanceof Error) throw a;
		return structuredClone(a);
	};
	return { fetchPage, calls, hold, release: (k: string) => held.get(k)?.(), pages };
}

describe('Rows', () => {
	it('reads the first page and keeps its total and matching', async () => {
		const f = fake({ 'a|': { items: [row('1'), row('2')], next_cursor: 'c1', total: 4712, matching: 312 }, 'a|c1': { items: [row('3')], next_cursor: null, total: null, matching: null } });
		const rows = new Rows(f.fetchPage);
		await rows.reset('a');
		expect(rows.items.map((r) => r.id)).toEqual(['1', '2']);
		expect(rows.hasMore).toBe(true);
		await rows.loadMore();
		expect(rows.items.map((r) => r.id)).toEqual(['1', '2', '3']);
		expect(rows.total).toBe(4712);
		expect(rows.matching).toBe(312);
		expect(rows.hasMore).toBe(false);
	});

	it('does not read a page twice at once, nor past the end', async () => {
		const f = fake({ 'a|': { items: [row('1')], next_cursor: 'c1', total: 2, matching: 2 }, 'a|c1': { items: [row('2')], next_cursor: null } });
		const rows = new Rows(f.fetchPage);
		await rows.reset('a');
		await Promise.all([rows.loadMore(), rows.loadMore()]);
		await rows.loadMore();
		expect(f.calls).toEqual(['a|', 'a|c1']);
	});

	it('never lets an older answer replace a newer one', async () => {
		const f = fake({ 'a|': { items: [row('old')], next_cursor: null, total: 9, matching: 9 }, 'b|': { items: [row('new')], next_cursor: null, total: 9, matching: 1 } });
		f.hold.add('a|');
		const rows = new Rows(f.fetchPage);
		const first = rows.reset('a');
		await rows.reset('b');
		f.release('a|');
		await first;
		expect(rows.items.map((r) => r.id)).toEqual(['new']);
		expect(rows.matching).toBe(1);
		expect(rows.loading).toBe(false);
	});

	it('keeps the rows and offers Try again when a later page fails', async () => {
		const f = fake({ 'a|': { items: [row('1')], next_cursor: 'c1', total: 2, matching: 2 }, 'a|c1': new Error('Server is busy.') });
		const rows = new Rows(f.fetchPage);
		await rows.reset('a');
		await rows.loadMore();
		expect(rows.items.map((r) => r.id)).toEqual(['1']);
		expect(rows.error).toBe('Server is busy.');
		expect(rows.total).toBe(2);
		f.pages['a|c1'] = { items: [row('2')], next_cursor: null };
		await rows.retry();
		expect(rows.error).toBeNull();
		expect(rows.items.map((r) => r.id)).toEqual(['1', '2']);
	});

	it('shows nothing of the old query when the first page of a new one fails', async () => {
		const f = fake({ 'a|': { items: [row('1')], next_cursor: null, total: 1, matching: 1 }, 'b|': new Error('Nope.') });
		const rows = new Rows(f.fetchPage);
		await rows.reset('a');
		await rows.reset('b');
		expect(rows.items).toEqual([]);
		expect(rows.error).toBe('Nope.');
		expect(rows.ready).toBe(false);
		f.pages['b|'] = { items: [row('2')], next_cursor: null, total: 1, matching: 1 };
		await rows.retry();
		expect(rows.items.map((r) => r.id)).toEqual(['2']);
	});

	it('keeps the old rows, not ready, until the first page of a new query answers', async () => {
		const f = fake({ 'a|': { items: [row('1')], next_cursor: 'c', total: 1, matching: 1 }, 'b|': { items: [row('2')], next_cursor: null, total: 1, matching: 1 } });
		f.hold.add('b|');
		const rows = new Rows(f.fetchPage);
		await rows.reset('a');
		const p = rows.reset('b');
		expect(rows.items.map((r) => r.id)).toEqual(['1']);
		expect(rows.ready).toBe(false);
		expect(rows.hasMore).toBe(false);
		f.release('b|');
		await p;
		expect(rows.items.map((r) => r.id)).toEqual(['2']);
		expect(rows.ready).toBe(true);
	});

	it('a refresh that was in flight during a save keeps the saved value', async () => {
		const f = fake({ 'a|': { items: [row('1', 'old')], next_cursor: null, total: 1, matching: 1 } });
		const rows = new Rows(f.fetchPage);
		await rows.reset('a');
		f.hold.add('a|');
		const slow = rows.refresh();
		rows.patch('1', { name: 'saved' });
		rows.pin('1', { name: 'saved' });
		f.release('a|');
		await slow;
		expect(rows.get('1')?.name).toBe('saved');
		rows.unpin('1');
	});

	it('starts over when the server no longer accepts the cursor', async () => {
		const stale = Object.assign(new Error('bad cursor'), { code: 'invalid_request' });
		const f = fake({ 'a|': { items: [row('1')], next_cursor: 'c1', total: 1, matching: 1 }, 'a|c1': stale });
		const rows = new Rows(f.fetchPage);
		await rows.reset('a');
		await rows.loadMore();
		expect(f.calls).toEqual(['a|', 'a|c1', 'a|']);
		expect(rows.error).toBeNull();
		expect(rows.items.map((r) => r.id)).toEqual(['1']);
	});

	it('refresh re-reads the pages on screen, and a query change meanwhile discards it', async () => {
		const f = fake({
			'a|': { items: [row('1'), row('2')], next_cursor: 'c1', total: 5, matching: 5 },
			'a|c1': { items: [row('3')], next_cursor: 'c2' },
			'b|': { items: [row('9')], next_cursor: null, total: 5, matching: 1 }
		});
		const rows = new Rows(f.fetchPage);
		await rows.reset('a');
		await rows.loadMore();
		f.pages['a|'] = { items: [row('1'), row('2', 'two')], next_cursor: 'c1', total: 6, matching: 6 };
		f.calls.length = 0;
		await rows.refresh();
		expect(f.calls).toEqual(['a|', 'a|c1']);
		expect(rows.get('2')?.name).toBe('two');
		expect(rows.total).toBe(6);

		f.hold.add('a|');
		const slow = rows.refresh();
		await rows.reset('b');
		f.release('a|');
		await slow;
		expect(rows.items.map((r) => r.id)).toEqual(['9']);
	});

	it('refresh leaves the screen alone when it fails', async () => {
		const f = fake({ 'a|': { items: [row('1')], next_cursor: null, total: 1, matching: 1 } });
		const rows = new Rows(f.fetchPage);
		await rows.reset('a');
		f.pages['a|'] = new Error('down');
		await rows.refresh();
		expect(rows.items.map((r) => r.id)).toEqual(['1']);
		expect(rows.error).toBeNull();
	});

	it('patches a saved cell at once, and removes rows', async () => {
		const f = fake({ 'a|': { items: [row('1'), row('2')], next_cursor: null, total: 2, matching: 2 } });
		const rows = new Rows(f.fetchPage);
		await rows.reset('a');
		rows.patch('1', { name: 'Anita' });
		expect(rows.get('1')?.name).toBe('Anita');
		rows.patch('zzz', { name: 'x' });
		rows.remove(['2']);
		expect(rows.items.map((r) => r.id)).toEqual(['1']);
		expect(rows.matching).toBe(1);
	});

	it('shows a row that moved between pages once', () => {
		expect(dedupe([row('1'), row('2')], [row('2'), row('3')]).map((r) => r.id)).toEqual(['1', '2', '3']);
	});
});

import { countWords } from './rows.svelte';
describe('countWords', () => {
	const c = (o: Partial<Parameters<typeof countWords>[0]>) => ({ total: null, matching: null, loaded: 0, complete: false, ...o });
	it('says the total, and "312 of 4,712" when something is left out', () => {
		expect(countWords(c({ total: 4712, matching: 4712 }), 'people')).toBe('4,712 people');
		expect(countWords(c({ total: 4712, matching: 312 }), 'people')).toBe('312 of 4,712 people');
		expect(countWords(c({ total: 1, matching: 1 }), 'companies', 'company')).toBe('1 company');
	});
	it('with a filter or search on, reads "20 of 20 people"', () => {
		expect(countWords(c({ total: 20, matching: 20, filtered: true }), 'people')).toBe('20 of 20 people');
	});
	it('on an older server counts the loaded rows only when the list is complete', () => {
		expect(countWords(c({ loaded: 6, complete: true }), 'companies')).toBe('6 companies');
		expect(countWords(c({ loaded: 100, complete: false }), 'companies')).toBe('');
	});
});
