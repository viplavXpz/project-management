/**
 * Saving a file from a signed storage link without leaving the app (CLIENT-10).
 *
 * Navigating the tab to the link replaces the whole page with the store's raw XML error when the
 * link has expired or the object is gone. Instead the link is first probed with a one-byte
 * ranged GET; only a good answer starts the real download, in a hidden frame (an attachment is
 * saved, and anything else could only replace the frame, never the page).
 */

export interface SaveDeps {
	fetch: typeof fetch;
	/** Starts the browser's download of `url` in a hidden frame. */
	open: (url: string) => void;
}

export type SaveResult = 'started' | 'unavailable';

/** Whether the link answers: a 2xx (200 or 206) is good, any other status is not. */
export async function linkWorks(url: string, doFetch: typeof fetch): Promise<boolean | 'unknown'> {
	try {
		const res = await doFetch(url, { method: 'GET', headers: { Range: 'bytes=0-0' } });
		void res.body?.cancel().catch(() => {});
		return res.ok;
	} catch {
		// No answer we may read (a store without CORS for this origin, or no network): the
		// frame will still try, and the page stays where it is.
		return 'unknown';
	}
}

export async function saveFromUrl(url: string, deps: SaveDeps): Promise<SaveResult> {
	if ((await linkWorks(url, deps.fetch)) === false) return 'unavailable';
	deps.open(url);
	return 'started';
}

/** The browser's way: a hidden frame, removed after a while. */
export function openHiddenFrame(url: string): void {
	const frame = document.createElement('iframe');
	frame.hidden = true;
	frame.setAttribute('aria-hidden', 'true');
	frame.src = url;
	document.body.appendChild(frame);
	setTimeout(() => frame.remove(), 5 * 60 * 1000);
}

export const DOWNLOAD_UNAVAILABLE =
	'This download link has expired, or the file is no longer in storage. Try again for a fresh link, and tell the studio if it keeps happening.';
