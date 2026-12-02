import { describe, expect, it } from 'vitest';
import { newIdempotencyKey, takeIdempotencyKey, withIdempotencyKey } from './idempotency';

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
