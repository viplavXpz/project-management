import { describe, expect, it } from 'vitest';
import {
	RECORD_LIMIT_TEXT,
	TOO_MANY_CODES_TEXT,
	errorText,
	rateLimitKey,
	signInWaitText
} from './errors';

const res429 = (body: unknown) =>
	new Response(JSON.stringify(body), { status: 429, headers: { 'content-type': 'application/json' } });

describe('rate_limited sentences (Plan 8 H4)', () => {
	it('words each limit on its own', async () => {
		expect(await errorText(res429({ error: 'rate_limited', limit: 'record' }))).toBe(RECORD_LIMIT_TEXT);
		// Gate P-6: the number, the window and what to do.
		expect(RECORD_LIMIT_TEXT).toMatch(/30 client decisions in the last hour/);
		expect(RECORD_LIMIT_TEXT).toMatch(/spread a catch-up over a few hours/i);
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

describe('wrong sign-in codes (gate P-2, P-6)', () => {
	it('says for how long and the three ways out', async () => {
		const res = new Response(JSON.stringify({ error: 'too_many_attempts' }), {
			status: 422,
			headers: { 'content-type': 'application/json' }
		});
		expect(await errorText(res)).toBe(TOO_MANY_CODES_TEXT);
		expect(TOO_MANY_CODES_TEXT).toMatch(/for the next day/);
		expect(TOO_MANY_CODES_TEXT).toMatch(/try again tomorrow/i);
		expect(TOO_MANY_CODES_TEXT).toMatch(/a device you have used before/);
		// Codes go by email only (30 Dec 2026): no other number to try.
		expect(TOO_MANY_CODES_TEXT).not.toMatch(/WhatsApp/);
		expect(TOO_MANY_CODES_TEXT).toMatch(/ask the studio to clear it/);
	});
});

describe('sign-in slowdown across browsers (FX1, SEC-1)', () => {
	it('says how long to wait, in seconds or minutes', async () => {
		expect(signInWaitText(15)).toMatch(/Wait 15 seconds, then enter your code again/);
		expect(signInWaitText(1)).toMatch(/Wait 1 second,/);
		expect(signInWaitText(61)).toMatch(/Wait 2 minutes,/);
		expect(signInWaitText(900)).toMatch(/Wait 15 minutes,/);
		expect(await errorText(res429({ error: 'rate_limited', limit: 'signin' }))).toMatch(/Wait a little/);
	});

	it('the daily stop mentions a device used before', () => {
		expect(TOO_MANY_CODES_TEXT).toMatch(/device you have used before/);
	});
});
