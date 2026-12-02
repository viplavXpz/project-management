import { browser } from '$app/env';
import { keyForRequest, requestSettled, requestSignature, takeIdempotencyKey } from './idempotency';

/**
 * Where the API lives. In the browser everything is same-origin (`/api/...`, proxied by Vite in
 * development and by Caddy in production). During server-side rendering the request goes
 * straight to the API server.
 */
const API_BASE: string = browser
	? ''
	: ((typeof process !== 'undefined' && process.env.API_BASE_URL) || 'http://127.0.0.1:8080');

export interface ApiInit extends RequestInit {
	/** The incoming `cookie` header, forwarded when rendering on the server. */
	cookie?: string | null;
}

/**
 * Call the API. Sends `credentials: 'include'` in the browser; during SSR it forwards the
 * visitor's `cookie` header so the API sees their session.
 */
export function api(fetchFn: typeof fetch, path: string, init: ApiInit = {}): Promise<Response> {
	const { cookie, headers: h, ...rest } = init;
	const headers = new Headers(h);
	if (!browser && cookie) headers.set('cookie', cookie);
	// One key per click (RACE-6): see ./idempotency.ts.
	const fresh = headers.has('idempotency-key') ? null : takeIdempotencyKey(rest.method);
	if (!fresh) return fetchFn(API_BASE + path, { ...rest, headers, credentials: 'include' });
	// After a lost response the same request goes out with the same key, so a write the server
	// already committed is not made twice.
	const signature = requestSignature(rest.method, path, rest.body);
	const key = keyForRequest(signature, fresh);
	headers.set('Idempotency-Key', key);
	return fetchFn(API_BASE + path, { ...rest, headers, credentials: 'include' }).then(
		(res) => {
			requestSettled(signature, key, true);
			return res;
		},
		(err: unknown) => {
			requestSettled(signature, key, false);
			throw err;
		}
	);
}

/** Send a JSON body with any method (PUT, PATCH, DELETE, POST). */
export function sendJson(
	fetchFn: typeof fetch,
	method: 'POST' | 'PUT' | 'PATCH' | 'DELETE',
	path: string,
	body?: unknown,
	init: ApiInit = {}
): Promise<Response> {
	const headers = new Headers(init.headers);
	if (body !== undefined) headers.set('content-type', 'application/json');
	return api(fetchFn, path, {
		...init,
		method,
		headers,
		body: body === undefined ? undefined : JSON.stringify(body)
	});
}

/** POST a JSON body. */
export function postJson(
	fetchFn: typeof fetch,
	path: string,
	body: unknown,
	init: ApiInit = {}
): Promise<Response> {
	const headers = new Headers(init.headers);
	headers.set('content-type', 'application/json');
	return api(fetchFn, path, { ...init, method: 'POST', headers, body: JSON.stringify(body) });
}
