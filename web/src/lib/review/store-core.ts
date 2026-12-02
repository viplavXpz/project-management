/**
 * The comment store's pure parts (D28), kept free of runes so they are unit-tested in Node:
 * merging a poll page into the list, and the poll schedule (every 20 s while the tab is
 * visible, at once on focus or when the tab comes back).
 *
 * Plan 7 (D24): while the live stream is healthy, a live hint wakes the poller at once and the
 * timer is only a slow fallback (every 5 minutes); after 30 s without live it is every 20 s
 * again.
 */
import type { Comment } from './types';

/** How often the review page asks for changes while visible. */
export const POLL_MS = 20_000;
/** The fallback pace while live updates are healthy (Plan 7 D24). */
export const LIVE_POLL_MS = 300_000;

export type Row = Comment;

/** One answer of `GET …/comments`: the whole list (`full`) or the changes since the cursor. */
export interface Page {
	comments: Row[];
	removed?: string[];
	full: boolean;
}

/** The list after a page: a full page replaces it; a changes page updates rows in place,
 *  appends new ones and drops the tombstones. Applying the same page twice changes nothing. */
export function mergePage(current: Row[], page: Page): Row[] {
	if (page.full) return [...page.comments];
	const removed = new Set(page.removed ?? []);
	const changed = new Map(page.comments.map((c) => [c.id, c]));
	const next: Row[] = [];
	for (const c of current) {
		if (removed.has(c.id)) continue;
		const updated = changed.get(c.id);
		next.push(updated ?? c);
		changed.delete(c.id);
	}
	for (const c of changed.values()) if (!removed.has(c.id)) next.push(c);
	return next;
}

/**
 * The order reads were asked in (STUDIO-11): an answer overtaken by a newer read's is dropped,
 * so a stale list never takes a comment saved meanwhile (and its selection) off the page.
 */
export function createReadOrder() {
	let asked = 0;
	let applied = 0;
	return {
		/** Before a request: its place in the order. */
		start: () => ++asked,
		/** Its answer arrived: whether it may be applied. */
		accept(n: number): boolean {
			if (n < applied) return false;
			applied = n;
			return true;
		}
	};
}

export interface PollerOptions {
	tick: () => void;
	/** Whether the tab is visible now (`document.visibilityState === 'visible'`). */
	visible: () => boolean;
	/** Where `focus` and `visibilitychange` are heard (the window and the document). */
	target: EventTarget;
	/** Also listen here (the document, for `visibilitychange`). */
	extra?: EventTarget;
	intervalMs?: number;
	/** Whether live updates are healthy now (then the timer polls only every 5 minutes). */
	live?: () => boolean;
	/** Subscribe to live hints for this data: `fn` polls at once. Returns the unsubscribe. */
	wake?: (fn: () => void) => () => void;
}

/** Start polling; returns the function that stops it. */
export function createPoller(o: PollerOptions): () => void {
	const every = o.intervalMs ?? POLL_MS;
	let last = Date.now();
	const tick = () => {
		last = Date.now();
		o.tick();
	};
	const timer = setInterval(() => {
		if (!o.visible()) return;
		if (o.live?.() && Date.now() - last < LIVE_POLL_MS) return;
		tick();
	}, every);
	const now = () => {
		if (o.visible()) tick();
	};
	const unwake = o.wake?.(now);
	const targets = [o.target, ...(o.extra ? [o.extra] : [])];
	for (const t of targets) {
		t.addEventListener('focus', now);
		t.addEventListener('visibilitychange', now);
	}
	return () => {
		clearInterval(timer);
		unwake?.();
		for (const t of targets) {
			t.removeEventListener('focus', now);
			t.removeEventListener('visibilitychange', now);
		}
	};
}
