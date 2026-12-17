import { describe, expect, it } from 'vitest';
import { REQUEST_TTL_MS, clearRequest, requestTemplate, requestedTemplate } from './compose-request.svelte';

describe('a template asked for the Email box (review, 17 Dec)', () => {
	it('is taken for its own person only, and not long after', () => {
		requestTemplate('p1', 't1', 1_000);
		expect(requestedTemplate('p2', 1_500)).toBeNull();
		expect(requestedTemplate('p1', 1_500)).toBe('t1');
		// Never applied out of the blue later (the box could not open meanwhile).
		expect(requestedTemplate('p1', 1_000 + REQUEST_TTL_MS + 1)).toBeNull();
		clearRequest();
		expect(requestedTemplate('p1', 1_500)).toBeNull();
	});
});
