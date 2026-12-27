import { describe, expect, it, vi } from 'vitest';
vi.mock('$app/env', () => ({ browser: true, dev: false, building: false, version: 't' }));
vi.mock('$app/navigation', () => ({ invalidateAll: async () => {} }));
import { keepReading, readApolloList, readingToResume, rememberReading, rememberedReading } from './api';

/**
 * What the import start does when the page opens and while it waits (round 6, 5.1): it goes on
 * with a remembered reading through `readingToResume` and `readApolloList({ token })`, and keeps
 * the reading with `keepReading`. (The tests run in Node with no page: the component's steps are
 * these calls.)
 */

function memory() {
	const m = new Map<string, string>();
	return { m, s: { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), removeItem: (k: string) => void m.delete(k) } };
}

function fakeFetch(answers: Array<[number, unknown]>) {
	const asked: string[] = [];
	const f = (async (input: RequestInfo | URL, init?: RequestInit) => {
		asked.push(`${init?.method ?? 'GET'} ${String(input).replace(/^.*\/api/, '/api')}`);
		const [status, body] = answers.shift() ?? [500, {}];
		return new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });
	}) as typeof fetch;
	return { f, asked };
}

describe('the import start on a return to the page (round 6, 5.1)', () => {
	it('goes on with the remembered reading: asks GET …/t9/preview, never a new reading', async () => {
		const { s } = memory();
		rememberReading({ list: 'big', token: 't9', started: 1000 }, s);
		const r = readingToResume(true, s, 5000);
		expect(r).toEqual({ list: 'big', token: 't9', started: 1000 });
		const { f, asked } = fakeFetch([[202, { token: 't9', rows: 700 }], [200, { token: 't9', rows: 700 }]]);
		const seen: number[] = [];
		await readApolloList(f, r!.list, (n) => seen.push(n), 0, () => false, { token: r!.token, remember: keepReading(r!.list, r!.started, () => true, s) });
		expect(asked).toEqual(['GET /api/sales/imports/t9/preview', 'GET /api/sales/imports/t9/preview']);
		expect(seen).toEqual([700]);
		expect(rememberedReading(s)).toBeNull();
	});

	it('keeps the first start time while it waits', async () => {
		const { s } = memory();
		const { f } = fakeFetch([[202, { token: 't9', rows: 1 }]]);
		await readApolloList(f, 'big', () => {}, 0, () => true, { token: 't9', remember: keepReading('big', 1000, () => true, s) });
		expect(rememberedReading(s, 2000)).toEqual({ list: 'big', token: 't9', started: 1000 });
	});

	it('with Apollo not set up, forgets the remembered reading and asks nothing', () => {
		const { m, s } = memory();
		rememberReading({ list: 'big', token: 't9', started: 1000 }, s);
		expect(readingToResume(false, s, 2000)).toBeNull();
		expect(m.size).toBe(0);
	});

	it('after "Stop waiting", a late answer does not remember the reading again', async () => {
		const { s } = memory();
		let live = true;
		const { f } = fakeFetch([[202, { token: 't1', rows: 0 }]]);
		const wait = readApolloList(f, 'big', () => {}, 0, () => !live, { remember: keepReading('big', 1000, () => live, s) });
		// Stop waiting: the run ends and the reading is forgotten before the answer comes.
		live = false;
		rememberReading(null, s);
		expect(await wait).toEqual({ ok: false, message: '' });
		expect(rememberedReading(s)).toBeNull();
	});
});
