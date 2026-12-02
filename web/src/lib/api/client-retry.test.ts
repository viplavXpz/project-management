import { describe, expect, it, vi } from 'vitest';

vi.mock('$app/env', () => ({ browser: true }));

import { postJson } from './client';
import { newIdempotencyKey, withIdempotencyKey } from './idempotency';

/** Each call of a click: a fresh key, as `mutator.run` makes one. */
function click(fetchFn: typeof fetch, path: string, body: unknown) {
	return withIdempotencyKey(newIdempotencyKey(), () => postJson(fetchFn, path, body));
}

function keyOf(call: unknown[]): string | null {
	return new Headers((call[1] as RequestInit).headers).get('idempotency-key');
}

describe('api() retries a lost request with its key (RACE-6)', () => {
	it('reuses the key after a network failure, then forgets it once answered', async () => {
		const down = vi.fn(async () => {
			throw new TypeError('network');
		});
		await expect(click(down as unknown as typeof fetch, '/api/x', { n: 1 })).rejects.toThrow();
		const first = keyOf(down.mock.calls[0]);
		expect(first).toBeTruthy();

		const refused = vi.fn(async () => new Response('{}', { status: 422 }));
		const res = await click(refused as unknown as typeof fetch, '/api/x', { n: 1 });
		expect(res.status).toBe(422);
		expect(keyOf(refused.mock.calls[0])).toBe(first);

		const next = vi.fn(async () => new Response(null, { status: 204 }));
		await click(next as unknown as typeof fetch, '/api/x', { n: 1 });
		expect(keyOf(next.mock.calls[0])).not.toBe(first);
	});

	it('keeps a fresh key when the request differs', async () => {
		const down = vi.fn(async () => {
			throw new TypeError('network');
		});
		await expect(click(down as unknown as typeof fetch, '/api/y', { n: 1 })).rejects.toThrow();
		const other = vi.fn(async () => new Response(null, { status: 204 }));
		await click(other as unknown as typeof fetch, '/api/y', { n: 2 });
		expect(keyOf(other.mock.calls[0])).not.toBe(keyOf(down.mock.calls[0]));
	});
});
