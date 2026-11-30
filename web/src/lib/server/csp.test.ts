import { afterEach, describe, expect, it, vi } from 'vitest';
import { parseStorageOrigins, withStorageOrigins } from './csp';

// The production directives as SvelteKit renders them (plus a nonce it adds per request).
const BASE =
	"default-src 'self'; script-src 'self' 'wasm-unsafe-eval' 'nonce-abc'; worker-src 'self' blob:; " +
	"connect-src 'self'; img-src 'self' data: blob:; media-src 'self' blob:; " +
	"style-src 'self' 'unsafe-inline'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'";

function directives(header: string): Map<string, string[]> {
	return new Map(
		header
			.split(';')
			.map((d) => d.trim().split(/\s+/))
			.filter((parts) => parts[0])
			.map(([name, ...values]) => [name, values])
	);
}

afterEach(() => vi.unstubAllEnvs());

describe('withStorageOrigins', () => {
	it('appends_to_exact_directives', () => {
		vi.stubEnv('NODE_ENV', 'production');
		const out = directives(withStorageOrigins(BASE, ['https://s3.eu-central-003.backblazeb2.com']));
		const before = directives(BASE);
		const origin = 'https://s3.eu-central-003.backblazeb2.com';
		for (const d of ['media-src', 'img-src', 'connect-src']) {
			expect(out.get(d)).toEqual([...before.get(d)!, origin]);
		}
		// Every other directive is untouched, in the same order.
		expect([...out.keys()]).toEqual([...before.keys()]);
		for (const [d, values] of before) {
			if (!['media-src', 'img-src', 'connect-src'].includes(d)) expect(out.get(d)).toEqual(values);
		}
		// A path, query or trailing slash is reduced to the bare origin (CSP matches origins).
		const trimmed = directives(withStorageOrigins(BASE, [`${origin}/xperienz/?x=1`]));
		expect(trimmed.get('media-src')).toEqual(["'self'", 'blob:', origin]);
		// A directive the header lacks is created ('self' plus the origin), never left to
		// default-src, which would then refuse the storage origin.
		const lacking = directives(withStorageOrigins("default-src 'self'", [origin]));
		expect(lacking.get('media-src')).toEqual(["'self'", origin]);
		expect(lacking.get('default-src')).toEqual(["'self'"]);
		// No origins, or no header (the dev server sends none): unchanged.
		expect(withStorageOrigins(BASE, [])).toBe(BASE);
		expect(withStorageOrigins('', [origin])).toBe('');
	});

	it('refuses_wildcards_and_non_https_in_prod', () => {
		vi.stubEnv('NODE_ENV', 'production');
		vi.stubEnv('CSP_ALLOW_HTTP_STORAGE', '');
		for (const bad of [
			'*',
			'https://*',
			'https://*.backblazeb2.com',
			'*.backblazeb2.com',
			'http://localhost:3900',
			'http://s3.example.com',
			'blob:',
			'data:',
			"'unsafe-eval'",
			'https://a.example.com https://b.example.com',
			'https://a.example.com;script-src *',
			'ftp://files.example.com',
			'https://user:pw@s3.example.com',
			'not a url'
		]) {
			expect(() => withStorageOrigins(BASE, [bad]), bad).toThrow(/STORAGE_ORIGINS/);
		}
		// Outside production, plain-http loopback storage (the local Garage) is allowed...
		vi.stubEnv('NODE_ENV', 'development');
		expect(directives(withStorageOrigins(BASE, ['http://localhost:3900'])).get('media-src')).toContain(
			'http://localhost:3900'
		);
		expect(() => withStorageOrigins(BASE, ['http://s3.example.com'])).toThrow(/STORAGE_ORIGINS/);
		expect(() => withStorageOrigins(BASE, ['*'])).toThrow(/STORAGE_ORIGINS/);
		// ...and in production only with the production-build test's explicit switch.
		vi.stubEnv('NODE_ENV', 'production');
		vi.stubEnv('CSP_ALLOW_HTTP_STORAGE', '1');
		expect(directives(withStorageOrigins(BASE, ['http://127.0.0.1:3900'])).get('img-src')).toContain(
			'http://127.0.0.1:3900'
		);
		expect(() => withStorageOrigins(BASE, ['http://s3.example.com'])).toThrow(/STORAGE_ORIGINS/);
	});

	it('idempotent', () => {
		vi.stubEnv('NODE_ENV', 'production');
		const origins = ['https://a.example.com', 'https://b.example.com', 'https://a.example.com/'];
		const once = withStorageOrigins(BASE, origins);
		expect(withStorageOrigins(once, origins)).toBe(once);
		expect(directives(once).get('connect-src')).toEqual([
			"'self'",
			'https://a.example.com',
			'https://b.example.com'
		]);
	});
});

describe('parseStorageOrigins', () => {
	it('splits on commas and whitespace and drops empties', () => {
		expect(parseStorageOrigins(undefined)).toEqual([]);
		expect(parseStorageOrigins(' https://a.example.com, ,https://b.example.com ')).toEqual([
			'https://a.example.com',
			'https://b.example.com'
		]);
	});
});
