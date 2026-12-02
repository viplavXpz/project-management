/**
 * Saving a file from a signed storage link without leaving the app (CLIENT-10).
 *
 * Navigating the tab to the link replaces the whole page with the store's raw XML error when the
 * link has expired or the object is gone. Instead the link is first probed with a one-byte
 * ranged GET; only a good answer starts the real download, by clicking a temporary link (the
 * store answers with `Content-Disposition: attachment`, so the browser saves and the page stays).
 *
 * Not a hidden frame (XSEC-3): the production Content-Security-Policy has no `frame-src`, so a
 * frame to the storage origin is blocked in silence.
 */

export interface SaveDeps {
	fetch: typeof fetch;
	/** Starts the browser's download of `url`. */
	open: (url: string) => void;
}

export type SaveResult = 'started' | 'unavailable';

/**
 * Whether the link answers: a 2xx (200 or 206) is good, so is 416 (an empty file has no first
 * byte); any other status is not. No readable answer (no network, or an error answer without
 * CORS headers) is not either: opening such a link could replace the app with an error page. The
 * app's origin may read the store, as uploads and players need it too.
 */
export async function linkWorks(url: string, doFetch: typeof fetch): Promise<boolean> {
	try {
		// Not cached: the browser would otherwise build the download on the one byte it already has
		// (extra requests to the store, each of which can fail).
		const res = await doFetch(url, {
			method: 'GET',
			headers: { Range: 'bytes=0-0' },
			cache: 'no-store'
		});
		void res.body?.cancel().catch(() => {});
		return res.ok || res.status === 416;
	} catch {
		return false;
	}
}

export async function saveFromUrl(url: string, deps: SaveDeps): Promise<SaveResult> {
	if (!(await linkWorks(url, deps.fetch))) return 'unavailable';
	deps.open(url);
	return 'started';
}

/** The browser's way: a link to the attachment, clicked and removed. */
export function clickDownload(url: string): void {
	const a = document.createElement('a');
	a.href = url;
	a.download = '';
	a.rel = 'noopener';
	a.hidden = true;
	document.body.appendChild(a);
	a.click();
	a.remove();
}

export const DOWNLOAD_UNAVAILABLE =
	'This download link has expired, or the file is no longer in storage. Try again for a fresh link, and tell the studio if it keeps happening.';
