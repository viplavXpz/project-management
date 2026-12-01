import { describe, expect, it } from 'vitest';
import { errorText, rateLimitKey } from './errors';

const res429 = (body: unknown) =>
	new Response(JSON.stringify(body), { status: 429, headers: { 'content-type': 'application/json' } });

describe('rate_limited sentences (Plan 8 H4)', () => {
	it('words each limit on its own', async () => {
		expect(await errorText(res429({ error: 'rate_limited', limit: 'record' }))).toMatch(
			/recorded many client decisions/
		);
		expect(await errorText(res429({ error: 'rate_limited', limit: 'export' }))).toMatch(/exported 20/);
		expect(await errorText(res429({ error: 'rate_limited', limit: 'privacy' }))).toMatch(
			/personal-data exports or erasures/
		);
	});

	it('falls back to the general sentence', async () => {
		const general = 'Too many requests. Please wait a moment and try again.';
		expect(await errorText(res429({ error: 'rate_limited' }))).toBe(general);
		expect(await errorText(res429({ error: 'rate_limited', limit: 'unknown' }))).toBe(general);
		expect(rateLimitKey({ error: 'rate_limited', limit: '../x' })).toBe('rate_limited');
		expect(rateLimitKey({ error: 'not_found', limit: 'record' })).toBe('not_found');
	});

	it('lets a screen override the limit sentence', async () => {
		expect(
			await errorText(res429({ error: 'rate_limited', limit: 'record' }), {
				rate_limited_record: 'custom'
			})
		).toBe('custom');
	});
});
