import { describe, expect, it } from 'vitest';
import {
	keyForRequest,
	newIdempotencyKey,
	requestSignature,
	requestSettled,
	takeIdempotencyKey,
	withIdempotencyKey
} from './idempotency';

describe('idempotency keys', () => {
	it('makes keys the API accepts', () => {
		const k = newIdempotencyKey();
		expect(k).toMatch(/^[A-Za-z0-9._:-]{8,100}$/);
		expect(newIdempotencyKey()).not.toBe(k);
	});

	it('hands the key to the first POST of the click only', () => {
		const seen: (string | null)[] = [];
		withIdempotencyKey('click-key-0001', () => {
			seen.push(takeIdempotencyKey('POST'));
			seen.push(takeIdempotencyKey('POST'));
		});
		expect(seen).toEqual(['click-key-0001', null]);
	});

	it('gives nothing to a GET or outside a click', () => {
		withIdempotencyKey('click-key-0002', () => {
			expect(takeIdempotencyKey('GET')).toBeNull();
			expect(takeIdempotencyKey(undefined)).toBeNull();
			expect(takeIdempotencyKey('POST')).toBe('click-key-0002');
		});
		expect(takeIdempotencyKey('POST')).toBeNull();
	});

	it('does not leak a key when the request throws before sending', () => {
		expect(() =>
			withIdempotencyKey('click-key-0003', () => {
				throw new Error('boom');
			})
		).toThrow('boom');
		expect(takeIdempotencyKey('POST')).toBeNull();
	});
});

describe('retry after a lost response (RACE-6)', () => {
	const sig = requestSignature('POST', '/api/projects/p/milestones', '{"name":"Layout"}');

	it('sends the same key again for the same request after a network failure', () => {
		const first = keyForRequest(sig, 'click-key-0010');
		expect(first).toBe('click-key-0010');
		requestSettled(sig, first, false);
		// A new click, a new fresh key, the same method, URL and body: the old key is reused.
		expect(keyForRequest(sig, 'click-key-0011')).toBe('click-key-0010');
		requestSettled(sig, 'click-key-0010', false);
		expect(keyForRequest(sig, 'click-key-0012')).toBe('click-key-0010');
	});

	it('uses a fresh key once the server has answered, whatever the answer', () => {
		requestSettled(sig, 'click-key-0020', false);
		expect(keyForRequest(sig, 'click-key-0021')).toBe('click-key-0020');
		requestSettled(sig, 'click-key-0020', true);
		expect(keyForRequest(sig, 'click-key-0022')).toBe('click-key-0022');
	});

	it('does not reuse the key for another body, URL or method', () => {
		requestSettled(sig, 'click-key-0030', false);
		for (const other of [
			requestSignature('POST', '/api/projects/p/milestones', '{"name":"Edit"}'),
			requestSignature('POST', '/api/projects/q/milestones', '{"name":"Layout"}'),
			requestSignature('PUT', '/api/projects/p/milestones', '{"name":"Layout"}')
		]) {
			expect(keyForRequest(other, 'click-key-0031')).toBe('click-key-0031');
		}
		// A body that cannot be compared (a file) never reuses a key.
		expect(requestSignature('POST', '/api/x', new Blob(['x']))).toBeNull();
		expect(keyForRequest(null, 'click-key-0032')).toBe('click-key-0032');
		requestSettled(null, 'click-key-0032', false);
		expect(keyForRequest(null, 'click-key-0033')).toBe('click-key-0033');
	});

	it('forgets a failure after a while', () => {
		const now = Date.now();
		requestSettled(sig, 'click-key-0040', false, now - 11 * 60 * 1000);
		expect(keyForRequest(sig, 'click-key-0041')).toBe('click-key-0041');
	});
});
