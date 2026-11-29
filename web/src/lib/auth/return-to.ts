/**
 * Where to go after signing in. Only a same-origin relative path is accepted: it must start with
 * a single `/`, contain no backslash, space or control character (printable ASCII only) and be
 * at most 512 characters. Anything else is `/`. Mirrors the API's `sanitize_return_to`.
 */
export function safeReturnTo(raw: string | null | undefined): string {
	if (!raw) return '/';
	if (raw.length > 512 || !raw.startsWith('/') || raw.startsWith('//')) return '/';
	for (const ch of raw) {
		const c = ch.charCodeAt(0);
		if (c < 0x21 || c > 0x7e || ch === '\\') return '/';
	}
	return raw;
}
