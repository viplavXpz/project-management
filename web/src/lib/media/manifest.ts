/**
 * The signed playback manifest of one file (`GET /api/projects/{id}/files/{fid}/media`), kept
 * fresh while a player shows it. Its URLs live 1 h (D20): the handle re-fetches 5 minutes before
 * `expires_at` (half-way, for lifetimes under 10 minutes) and whenever the media element reports
 * an `error`, which is what an expired or revoked URL looks like to `<video>` and `<img>`.
 *
 * Browser only: manifests are `no-store` and never rendered on the server, so this module calls
 * the same-origin `/api` path itself and does not import `$app/*` (it is unit-tested in Node).
 */
import type { MediaManifest } from './types';

/** A failed manifest request: `status` 404 means gone or not accessible (one uniform answer). */
export class ManifestError extends Error {
	constructor(
		readonly status: number,
		readonly code: string
	) {
		super(`manifest request failed: ${status} ${code}`);
		this.name = 'ManifestError';
	}
}

export function manifestPath(project: string, file: string): string {
	return `/api/projects/${encodeURIComponent(project)}/files/${encodeURIComponent(file)}/media`;
}

/** One fetch of the manifest. */
export async function fetchManifest(
	fetchFn: typeof fetch,
	project: string,
	file: string
): Promise<MediaManifest> {
	const res = await fetchFn(manifestPath(project, file), {
		credentials: 'include',
		cache: 'no-store',
		headers: { accept: 'application/json' }
	});
	if (!res.ok) {
		let code = 'request_failed';
		try {
			const body = (await res.json()) as { error?: unknown };
			if (typeof body.error === 'string') code = body.error;
		} catch {
			// Not JSON: keep the generic code.
		}
		throw new ManifestError(res.status, code);
	}
	return (await res.json()) as MediaManifest;
}

/** Refresh this long before expiry (unless the lifetime is short, see [`refreshDelay`]). */
export const REFRESH_MARGIN_MS = 5 * 60_000;
/** After a failed refresh, try again after this long. */
export const RETRY_MS = 30_000;
/** Media `error` events closer together than this cause one refresh, not a loop. */
export const ERROR_REFRESH_GAP_MS = 5_000;

/** How long to wait before refreshing a manifest that expires at `expiresAt`. */
export function refreshDelay(expiresAt: string, now: number): number {
	const remaining = Date.parse(expiresAt) - now;
	if (!Number.isFinite(remaining)) return RETRY_MS;
	const delay = remaining > 2 * REFRESH_MARGIN_MS ? remaining - REFRESH_MARGIN_MS : remaining / 2;
	return Math.max(1_000, Math.floor(delay));
}

export interface ManifestOptions {
	/** Called with every newer manifest (after a scheduled or error-driven refresh). */
	onChange?: (m: MediaManifest) => void;
	/** Called when a refresh fails (the handle retries on its own). */
	onError?: (e: unknown) => void;
	/** Clock and timers, replaceable in tests. */
	now?: () => number;
	setTimer?: (fn: () => void, ms: number) => unknown;
	clearTimer?: (t: unknown) => void;
}

export interface ManifestHandle {
	/** The newest manifest. */
	readonly current: MediaManifest;
	/** Re-fetch now (concurrent calls share one request). */
	refresh(): Promise<MediaManifest>;
	/** Schedule the next refresh for a manifest that expires at `expiresAt`. */
	refreshBefore(expiresAt: string): void;
	/** Refresh when `el` reports a media error (expired URL); returns a function that detaches. */
	watch(el: EventTarget): () => void;
	/** Stop all timers and listeners. */
	dispose(): void;
}

/** Load the manifest and keep it fresh. Rejects with [`ManifestError`] if the first load fails. */
export async function loadManifest(
	fetchFn: typeof fetch,
	project: string,
	file: string,
	options: ManifestOptions = {}
): Promise<ManifestHandle> {
	const now = options.now ?? (() => Date.now());
	const setTimer = options.setTimer ?? ((fn, ms) => setTimeout(fn, ms));
	const clearTimer = options.clearTimer ?? ((t) => clearTimeout(t as ReturnType<typeof setTimeout>));

	let current = await fetchManifest(fetchFn, project, file);
	let timer: unknown = null;
	let inflight: Promise<MediaManifest> | null = null;
	let lastErrorRefresh = -Infinity;
	let disposed = false;
	const detachers = new Set<() => void>();

	const schedule = (ms: number) => {
		if (timer !== null) clearTimer(timer);
		timer = disposed ? null : setTimer(() => void refreshQuietly(), ms);
	};

	const refresh = (): Promise<MediaManifest> => {
		if (inflight) return inflight;
		inflight = fetchManifest(fetchFn, project, file)
			.then((m) => {
				current = m;
				if (!disposed) {
					handle.refreshBefore(m.expires_at);
					options.onChange?.(m);
				}
				return m;
			})
			.finally(() => {
				inflight = null;
			});
		return inflight;
	};

	const refreshQuietly = async () => {
		try {
			await refresh();
		} catch (e) {
			if (disposed) return;
			options.onError?.(e);
			// A 404 means the file is gone or no longer visible: stop refreshing.
			if (!(e instanceof ManifestError && e.status === 404)) schedule(RETRY_MS);
		}
	};

	const handle: ManifestHandle = {
		get current() {
			return current;
		},
		refresh,
		refreshBefore(expiresAt: string) {
			schedule(refreshDelay(expiresAt, now()));
		},
		watch(el: EventTarget) {
			const onError = () => {
				const t = now();
				if (t - lastErrorRefresh < ERROR_REFRESH_GAP_MS) return;
				lastErrorRefresh = t;
				void refreshQuietly();
			};
			el.addEventListener('error', onError);
			const detach = () => {
				el.removeEventListener('error', onError);
				detachers.delete(detach);
			};
			detachers.add(detach);
			return detach;
		},
		dispose() {
			disposed = true;
			if (timer !== null) clearTimer(timer);
			timer = null;
			for (const d of [...detachers]) d();
		}
	};
	handle.refreshBefore(current.expires_at);
	return handle;
}
