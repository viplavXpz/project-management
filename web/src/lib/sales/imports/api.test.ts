import { describe, expect, it, vi } from 'vitest';
vi.mock('$app/env', () => ({ browser: true, dev: false, building: false, version: 't' }));
vi.mock('$app/navigation', () => ({ invalidateAll: async () => {} }));
import { APOLLO_ABANDONED, APOLLO_KEEP_MS, APOLLO_STALL_MS, APOLLO_TOO_LONG, readApolloList, refusal, rememberReading, rememberedReading } from './api';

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

	it('never gives up while the contacts read keep growing (round 6, 5.1)', async () => {
		// 40 asks, 1 minute apart, each with more contacts: 40 minutes, well past any flat limit.
		const answers: Array<[number, unknown]> = Array.from({ length: 40 }, (_, i) => [202, { token: 't1', rows: i * 100 }]);
		answers.push([200, preview]);
		const { f, asked } = fakeFetch(answers);
		let t = 0;
		const told: Array<string | null> = [];
		const r = await readApolloList(f, 'big', () => {}, 0, () => false, {
			now: () => (t += 60 * 1000),
			remember: (token) => told.push(token)
		});
		expect(r).toEqual({ ok: true, data: preview });
		expect(asked).toHaveLength(41);
		expect(told.slice(0, -1).every((x) => x === 't1')).toBe(true);
	});

	it('gives up once the count has not grown for 3 minutes, and forgets the reading (round 6, 5.1)', async () => {
		const answers: Array<[number, unknown]> = [[202, { token: 't1', rows: 0 }], [202, { token: 't1', rows: 500 }]];
		for (let i = 0; i < 20; i++) answers.push([202, { token: 't1', rows: 500 }]);
		const { f, asked } = fakeFetch(answers);
		let t = 0;
		const told: Array<string | null> = [];
		// Each look at the clock is one minute later.
		const r = await readApolloList(f, 'big', () => {}, 0, () => false, {
			now: () => (t += 60 * 1000),
			remember: (token) => told.push(token)
		});
		expect(r).toEqual({ ok: false, message: APOLLO_TOO_LONG });
		// 500 arrived on the 2nd ask; the 3rd and 4th are flat, the 5th is 3 minutes on.
		expect(asked).toHaveLength(5);
		expect(told.at(-1)).toBeNull();
		expect(APOLLO_STALL_MS).toBe(3 * 60 * 1000);
	});

	it('asks again after a passing error, keeping the reading; a 4xx ends it (round 6, 5.2)', async () => {
		let { f, asked } = fakeFetch([
			[202, { token: 't1', rows: 0 }],
			[503, {}],
			[502, {}],
			[202, { token: 't1', rows: 200 }],
			[504, {}],
			[200, preview]
		]);
		const told: Array<string | null> = [];
		let r = await readApolloList(f, 'big', () => {}, 0, () => false, { remember: (t) => told.push(t) });
		expect(r).toEqual({ ok: true, data: preview });
		expect(asked).toHaveLength(6);
		expect(told).toEqual(['t1', 't1', null]);

		// No answer at all, then the list.
		let calls = 0;
		const flaky = (async (input: RequestInfo | URL, init?: RequestInit) => {
			calls += 1;
			if (calls === 2) throw new TypeError('Failed to fetch');
			const body = calls === 1 ? { token: 't1', rows: 0 } : preview;
			return new Response(JSON.stringify(body), { status: calls === 1 ? 202 : 200, headers: { 'content-type': 'application/json' } });
		}) as typeof fetch;
		expect(await readApolloList(flaky, 'big', () => {}, 0)).toEqual({ ok: true, data: preview });

		// Too many in a row: the wait ends, the reading stays remembered for a return.
		({ f } = fakeFetch([[202, { token: 't1', rows: 0 }], [503, {}], [503, {}], [503, {}]]));
		told.length = 0;
		r = await readApolloList(f, 'big', () => {}, 0, () => false, { remember: (t) => told.push(t), retries: 2 });
		expect(r.ok).toBe(false);
		expect(told).toEqual(['t1']);

		// A 4xx is the end, said at once.
		({ f, asked } = fakeFetch([[202, { token: 't1', rows: 0 }], [422, { error: 'apollo_busy' }]]));
		told.length = 0;
		r = await readApolloList(f, 'big', () => {}, 0, () => false, { remember: (t) => told.push(t) });
		expect(r).toEqual({ ok: false, message: 'Apollo is busy. Try again in a few minutes.' });
		expect(asked).toHaveLength(2);
		expect(told).toEqual(['t1', null]);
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

	it('a remembered reading that is gone, or was stopped, starts afresh quietly (round 6, 5.1)', async () => {
		let { f } = fakeFetch([[404, { error: 'not_found' }]]);
		const told: Array<string | null> = [];
		expect(await readApolloList(f, 'big', () => {}, 0, () => false, { token: 'old', remember: (t) => told.push(t) })).toEqual({ ok: false, message: '' });
		({ f } = fakeFetch([[422, { error: 'preview_abandoned' }]]));
		expect(await readApolloList(f, 'big', () => {}, 0, () => false, { token: 'old', remember: (t) => told.push(t) })).toEqual({ ok: false, message: '' });
		expect(told).toEqual([null, null]);
		// While this page waited (not a return), it says why.
		({ f } = fakeFetch([[202, { token: 't1', rows: 0 }], [422, { error: 'preview_abandoned' }]]));
		expect(await readApolloList(f, 'big', () => {}, 0)).toEqual({ ok: false, message: APOLLO_ABANDONED });
	});

	it('says a too-wide file in a plain sentence (round 6, 5.6)', async () => {
		const res = new Response(JSON.stringify({ error: 'too_many_columns' }), { status: 422 });
		expect(await refusal(res)).toBe('This file has more than 200 columns. Keep only the columns you need, then try again.');
	});

	it('remembers one reading in storage, with its first start, and forgets it', () => {
		const m = new Map<string, string>();
		const s = { getItem: (k: string) => m.get(k) ?? null, setItem: (k: string, v: string) => void m.set(k, v), removeItem: (k: string) => void m.delete(k) };
		expect(rememberedReading(s)).toBeNull();
		rememberReading({ list: 'big', token: 't1', started: 1000 }, s);
		expect(rememberedReading(s, 2000)).toEqual({ list: 'big', token: 't1', started: 1000 });
		rememberReading(null, s);
		expect(rememberedReading(s)).toBeNull();
		m.set('xp:sales:apollo-reading', '{"list":1}');
		expect(rememberedReading(s)).toBeNull();
		// Older than a day: the server has cleared it; forgotten without asking.
		rememberReading({ list: 'big', token: 't1', started: 1000 }, s);
		expect(rememberedReading(s, 1000 + APOLLO_KEEP_MS + 1)).toBeNull();
		expect(m.size).toBe(0);
	});
});
