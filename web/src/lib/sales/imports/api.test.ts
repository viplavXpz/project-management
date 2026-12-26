import { describe, expect, it, vi } from 'vitest';
vi.mock('$app/env', () => ({ browser: true, dev: false, building: false, version: 't' }));
vi.mock('$app/navigation', () => ({ invalidateAll: async () => {} }));
import { readApolloList } from './api';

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
});
