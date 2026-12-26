import { describe, expect, it, vi } from 'vitest';
vi.mock('$app/env', () => ({ browser: true, dev: false, building: false, version: 't' }));
vi.mock('$app/navigation', () => ({ invalidateAll: async () => {} }));
import { APOLLO_ABANDONED, APOLLO_TOO_LONG, readApolloList, rememberReading, rememberedReading } from './api';

/** A fetch that answers `answers` in turn and records the paths it was asked. */
function fakeFetch(answers: Array<[number, unknown]>) {
	const asked: string[] = [];
	const f = (async (input: RequestInfo | URL, init?: RequestInit) => {
		asked.push(`${init?.method ?? 'GET'} ${String(input)}`);
		const [status, body] = answers.shift() ?? [500, {}];
		return new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });
	}) as typeof fetch;
	return { f, asked };
}

const preview = { token: 't1', rows: 2500, columns: [], counts: {}, summary: [], problems: [], suggested_list_name: 'Big list', file_name: null, suggested_market: 'india' };

describe('readApolloList (round 4, 9.6)', () => {
	it('asks for the preview until the list is read, and reports the contacts read', async () => {
		const { f, asked } = fakeFetch([
			[202, { token: 't1', rows: 0 }],
			[202, { token: 't1', rows: 1200 }],
			[200, preview]
		]);
		const seen: number[] = [];
		const r = await readApolloList(f, 'big', (n) => seen.push(n), 0);
		expect(r).toEqual({ ok: true, data: preview });
		expect(seen).toEqual([0, 1200]);
		expect(asked.map((a) => a.replace(/^(\w+) .*\/api/, '$1 /api'))).toEqual([
			'POST /api/sales/imports/preview',
			'GET /api/sales/imports/t1/preview',
			'GET /api/sales/imports/t1/preview'
		]);
	});

	it('says why the reading failed', async () => {
		const { f } = fakeFetch([
			[202, { token: 't1', rows: 0 }],
			[422, { error: 'apollo_key_cannot_read' }]
		]);
		const r = await readApolloList(f, 'big', () => {}, 0);
		expect(r).toEqual({ ok: false, message: 'The Apollo key cannot read saved lists. Allow it in Apollo, or import a file.' });
	});

	it('a refusal of the request itself is said at once', async () => {
		const { f, asked } = fakeFetch([[409, { error: 'apollo_not_set_up' }]]);
		const r = await readApolloList(f, 'big', () => {}, 0);
		expect(r).toEqual({ ok: false, message: 'Apollo is not set up yet.' });
		expect(asked).toHaveLength(1);
	});

	it('stops waiting when the page is left', async () => {
		const { f, asked } = fakeFetch([[202, { token: 't1', rows: 0 }]]);
		const r = await readApolloList(f, 'big', () => {}, 0, () => true);
		expect(r).toEqual({ ok: false, message: '' });
		expect(asked).toHaveLength(1);
	});

	it('gives up after a long run of 202s (round 5, 5.1)', async () => {
		const answers: Array<[number, unknown]> = Array.from({ length: 100 }, () => [202, { token: 't1', rows: 10 }]);
		const { f, asked } = fakeFetch(answers);
		let t = 0;
		const told: Array<string | null> = [];
		// Each look at the clock is 4 minutes later: the fourth "still reading" is past 15 minutes.
		const r = await readApolloList(f, 'big', () => {}, 0, () => false, {
			now: () => (t += 4 * 60 * 1000),
			remember: (token) => told.push(token)
		});
		expect(r).toEqual({ ok: false, message: APOLLO_TOO_LONG });
		expect(asked.length).toBeLessThan(6);
		expect(told.at(-1)).toBeNull();
	});

	it('goes on with a remembered reading, and forgets it once it is over', async () => {
		const { f, asked } = fakeFetch([
			[202, { token: 't9', rows: 300 }],
			[200, preview]
		]);
		const told: Array<string | null> = [];
		const r = await readApolloList(f, 'big', () => {}, 0, () => false, { token: 't9', remember: (t) => told.push(t) });
		expect(r).toEqual({ ok: true, data: preview });
		expect(asked.map((a) => a.replace(/^(\w+) .*\/api/, '$1 /api'))).toEqual(['GET /api/sales/imports/t9/preview', 'GET /api/sales/imports/t9/preview']);
		expect(told).toEqual(['t9', null]);
	});

	it('keeps the reading remembered when the page is left', async () => {
		const { f } = fakeFetch([[202, { token: 't1', rows: 0 }]]);
		const told: Array<string | null> = [];
		await readApolloList(f, 'big', () => {}, 0, () => true, { remember: (t) => told.push(t) });
		expect(told).toEqual(['t1']);
	});

	it('a remembered reading that is gone starts afresh quietly; an abandoned one says why', async () => {
		let { f } = fakeFetch([[404, { error: 'not_found' }]]);
		expect(await readApolloList(f, 'big', () => {}, 0, () => false, { token: 'old' })).toEqual({ ok: false, message: '' });
		({ f } = fakeFetch([[422, { error: 'preview_abandoned' }]]));
		expect(await readApolloList(f, 'big', () => {}, 0, () => false, { token: 'old' })).toEqual({ ok: false, message: APOLLO_ABANDONED });
	});

	it('remembers one reading in storage, and forgets it', () => {
		const m = new Map<string, string>();
		const s = { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), removeItem: (k: string) => void m.delete(k) };
		expect(rememberedReading(s)).toBeNull();
		rememberReading({ list: 'big', token: 't1' }, s);
		expect(rememberedReading(s)).toEqual({ list: 'big', token: 't1' });
		rememberReading(null, s);
		expect(rememberedReading(s)).toBeNull();
		m.set('xp:sales:apollo-reading', '{"list":1}');
		expect(rememberedReading(s)).toBeNull();
	});
});
