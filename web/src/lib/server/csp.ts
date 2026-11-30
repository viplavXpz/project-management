/**
 * The storage origin in the Content-Security-Policy (D22).
 *
 * Signed media URLs point at the object store (B2 in production, the local Garage in tests),
 * whose origin differs per environment while one production build serves them all. SvelteKit
 * generates the header from the fixed directives in `vite.config.ts`; `hooks.server.ts` then adds
 * the configured `STORAGE_ORIGINS` here, at runtime, to exactly the three directives media needs.
 *
 * Pure (no `$app` / `$env` imports) so it is unit-tested in Node.
 */

/** The directives a storage origin is added to: `<video>`/`<audio>`, `<img>`, and `fetch`/XHR
 *  (multipart part PUTs, manifest-driven range reads, the 3D viewer's loaders). Nothing else:
 *  never `script-src`, `worker-src` or `default-src`. */
const MEDIA_DIRECTIVES = ['media-src', 'img-src', 'connect-src'] as const;

const LOOPBACK = new Set(['localhost', '127.0.0.1', '[::1]']);

/** Whether plain-http storage on a loopback host is allowed: outside production (the dev
 *  server), or in the production-build test that sets `CSP_ALLOW_HTTP_STORAGE=1`. */
function httpLoopbackAllowed(): boolean {
	return process.env.NODE_ENV !== 'production' || process.env.CSP_ALLOW_HTTP_STORAGE === '1';
}

/** One configured origin as a CSP source (`scheme://host[:port]`), or an error naming it.
 *  Refuses anything that could widen the policy: wildcards, keywords, schemes, several sources
 *  in one entry, a directive separator, credentials, and non-https origins (except loopback http
 *  where [`httpLoopbackAllowed`]). */
function storageOrigin(raw: string): string {
	const refuse = (why: string) =>
		new Error(`STORAGE_ORIGINS: refusing ${JSON.stringify(raw)} (${why})`);
	if (/[\s;,*'"]/.test(raw)) throw refuse('wildcards, quotes, spaces and separators are not allowed');
	let url: URL;
	try {
		url = new URL(raw);
	} catch {
		throw refuse('not an absolute URL');
	}
	if (url.username || url.password) throw refuse('credentials are not allowed');
	if (!url.hostname) throw refuse('no host');
	if (url.protocol === 'https:') return url.origin;
	if (url.protocol === 'http:' && LOOPBACK.has(url.hostname) && httpLoopbackAllowed()) {
		return url.origin;
	}
	throw refuse('only https:// origins are allowed');
}

/** `STORAGE_ORIGINS` (comma- or space-separated) as a list; empty when unset. */
export function parseStorageOrigins(raw: string | undefined): string[] {
	return (raw ?? '').split(/[\s,]+/).filter(Boolean);
}

/**
 * Adds `origins` to `media-src`, `img-src` and `connect-src` of a CSP `header`, and changes
 * nothing else. Each origin is validated and reduced to its bare origin; duplicates (with the
 * header or each other) are dropped, so applying it twice gives the same header. A media
 * directive the header lacks is created as `'self' <origins>` (leaving it to `default-src` would
 * refuse the storage origin). An empty header (the dev server sends none) stays empty.
 *
 * Throws on a refused origin: a misconfigured policy must fail loudly, never silently widen.
 */
export function withStorageOrigins(header: string, origins: string[]): string {
	const sources = [...new Set(origins.map(storageOrigin))];
	if (!header.trim() || sources.length === 0) return header;

	const parts = header
		.split(';')
		.map((d) => d.trim())
		.filter(Boolean)
		.map((d) => d.split(/\s+/));
	for (const name of MEDIA_DIRECTIVES) {
		let directive = parts.find((p) => p[0].toLowerCase() === name);
		if (!directive) {
			directive = [name, "'self'"];
			parts.push(directive);
		}
		for (const s of sources) if (!directive.includes(s)) directive.push(s);
	}
	return parts.map((p) => p.join(' ')).join('; ');
}
