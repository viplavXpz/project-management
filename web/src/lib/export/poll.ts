/**
 * Plan 8 H3 (D6): wait for a decision-history PDF. The page asks `GET /api/exports/{id}` every
 * 2 seconds for at most 2 minutes, stops as soon as the export is ready (with its 5-minute
 * download link) or has failed, and stops when the person leaves the page. A failed request is
 * asked again: a network blip is not a failed export.
 */

/** `GET /api/exports/{id}` (`ExportStatus` in the API contract). */
export interface ExportStatusView {
	export_id: string;
	status: 'queued' | 'ready' | 'failed' | 'expired';
	rows: number;
	fingerprint: string;
	expires_at: string;
	url?: string | null;
}

export const POLL_INTERVAL_MS = 2_000;
export const POLL_CAP_MS = 120_000;

export type PollResult =
	| { kind: 'ready'; status: ExportStatusView }
	| { kind: 'failed' }
	| { kind: 'timeout' }
	| { kind: 'aborted' };

export interface PollOptions {
	signal?: AbortSignal;
	interval?: number;
	cap?: number;
	now?: () => number;
	sleep?: (ms: number, signal?: AbortSignal) => Promise<void>;
}

function realSleep(ms: number, signal?: AbortSignal): Promise<void> {
	return new Promise((resolve, reject) => {
		if (signal?.aborted) return reject(new DOMException('aborted', 'AbortError'));
		const timer = setTimeout(() => {
			signal?.removeEventListener('abort', onAbort);
			resolve();
		}, ms);
		function onAbort() {
			clearTimeout(timer);
			reject(new DOMException('aborted', 'AbortError'));
		}
		signal?.addEventListener('abort', onAbort, { once: true });
	});
}

/**
 * Ask `fetchStatus` until the export is ready or failed, the time is up, or `signal` aborts.
 * `fetchStatus` answers `null` for a request that failed (asked again on the next turn).
 */
export async function pollExport(
	fetchStatus: (signal?: AbortSignal) => Promise<ExportStatusView | null>,
	opts: PollOptions = {}
): Promise<PollResult> {
	const interval = opts.interval ?? POLL_INTERVAL_MS;
	const cap = opts.cap ?? POLL_CAP_MS;
	const now = opts.now ?? (() => Date.now());
	const sleep = opts.sleep ?? realSleep;
	const deadline = now() + cap;
	for (;;) {
		if (opts.signal?.aborted) return { kind: 'aborted' };
		let st: ExportStatusView | null = null;
		try {
			st = await fetchStatus(opts.signal);
		} catch {
			st = null;
		}
		if (opts.signal?.aborted) return { kind: 'aborted' };
		if (st?.status === 'ready' && st.url) return { kind: 'ready', status: st };
		if (st?.status === 'failed' || st?.status === 'expired') return { kind: 'failed' };
		if (now() + interval > deadline) return { kind: 'timeout' };
		try {
			await sleep(interval, opts.signal);
		} catch {
			return { kind: 'aborted' };
		}
	}
}
