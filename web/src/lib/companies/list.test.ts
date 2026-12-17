import { describe, expect, it, vi } from 'vitest';

// The client module reads SvelteKit's `$app/env`, which does not exist in a unit test.
vi.mock('$lib/api/client', () => ({ api: (fetchFn: typeof fetch, path: string) => fetchFn(path) }));

import { companyLabel, listCompanies, matchCompany } from './list';

const client = { id: 'c1', name: 'Acme', client_since: '2026-12-01T00:00:00Z' };
const prospect = { id: 'p1', name: 'Zenith', client_since: null };
const sameName = { id: 'p2', name: 'Acme', client_since: null };

describe('the New project client list', () => {
	it('says a prospect is one', () => {
		expect(companyLabel(client)).toBe('Acme');
		expect(companyLabel(prospect)).toBe('Zenith (prospect)');
	});
	it('matches the label, or the name in any letter case', () => {
		expect(matchCompany([client, prospect], 'zenith (prospect)')?.id).toBe('p1');
		expect(matchCompany([client, prospect], ' ZENITH ')?.id).toBe('p1');
		expect(matchCompany([client, prospect], 'Nobody')).toBeUndefined();
		expect(matchCompany([client, prospect], '')).toBeUndefined();
	});
	it('prefers the client when a prospect has the same name', () => {
		expect(matchCompany([sameName, client], 'acme')?.id).toBe('c1');
		expect(matchCompany([sameName, client], 'Acme (prospect)')?.id).toBe('p2');
	});
});

describe('listCompanies', () => {
	const page = (items: unknown[], next: string | null) => new Response(JSON.stringify({ items, next_cursor: next }), { status: 200 });
	it('follows every cursor and asks for the stage', async () => {
		const seen: string[] = [];
		const fetchFn = vi.fn(async (url: string) => {
			seen.push(url);
			return url.includes('cursor=n1') ? page([prospect], null) : page([client], 'n1');
		}) as unknown as typeof fetch;
		const all = await listCompanies(fetchFn, { stage: 'client' });
		expect(all?.map((c) => c.id)).toEqual(['c1', 'p1']);
		expect(seen).toHaveLength(2);
		expect(seen[0]).toContain('stage=client');
		expect(seen[1]).toContain('cursor=n1');
	});
	it('says null when the first page fails', async () => {
		const fetchFn = (async () => new Response('{}', { status: 500 })) as unknown as typeof fetch;
		expect(await listCompanies(fetchFn)).toBeNull();
	});
});
