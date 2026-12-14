/**
 * Reading something an older API may not have yet (views, choices): a 404 (or 405/501) is "not
 * available" and answers `null`, quietly; any other failure throws an Error with the server's
 * sentence. (The browser itself may still print its own line for a 404 in the network panel; the
 * page code throws nothing and logs nothing.)
 */
export const NOT_AVAILABLE = new Set([404, 405, 501]);

export async function getOptional<T>(fetchFn: typeof fetch, path: string, init: RequestInit = {}): Promise<T | null> {
	const res = await fetchFn(path, { credentials: 'include', ...init });
	if (NOT_AVAILABLE.has(res.status)) return null;
	if (!res.ok) {
		let message = 'That could not be read. Try again.';
		try {
			const body = (await res.json()) as { message?: string };
			if (body?.message) message = body.message;
		} catch {
			/* no body */
		}
		throw Object.assign(new Error(message), { status: res.status });
	}
	if (res.status === 204) return null;
	return (await res.json()) as T;
}
