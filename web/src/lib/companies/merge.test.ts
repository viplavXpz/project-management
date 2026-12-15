import { describe, expect, it } from 'vitest';
import { keepOf, mergeBody, mergeTitle } from './merge';

type C = { id: string; client_since: string | null };
const prospect: C = { id: 'p', client_since: null };
const client: C = { id: 'c', client_since: '2026-12-01T00:00:00Z' };
const client2: C = { id: 'c2', client_since: '2026-11-01T00:00:00Z' };
const prospect2: C = { id: 'p2', client_since: null };

describe('keepOf', () => {
	it('keeps the client when exactly one is a client', () => {
		expect(keepOf(prospect, client)).toBe(client);
		expect(keepOf(client, prospect)).toBe(client);
	});
	it('keeps the first given when both or neither are clients', () => {
		expect(keepOf(client, client2)).toBe(client);
		expect(keepOf(prospect, prospect2)).toBe(prospect);
	});
});

describe('the dialog words', () => {
	it('say what moves and that it cannot be undone', () => {
		expect(mergeTitle('Acme', 'ACME')).toBe('Merge Acme into ACME');
		expect(mergeBody('Acme', 'ACME')).toBe("Acme's people, projects and sign-in people move to ACME. Acme is removed. This cannot be undone.");
	});
});
