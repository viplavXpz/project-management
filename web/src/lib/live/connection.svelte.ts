/**
 * The browser end of the live stream (Plan 7 D24): one `EventSource` on `/api/live` per tab.
 *
 * - Changes are collected per batch and handed over at the batch's `sync`, whose id is the
 *   cursor a reopen resumes from (`?after=`: a manual reopen cannot set `Last-Event-ID`).
 * - Recovery after a phone switches networks: a watchdog reopens when nothing (the server's
 *   25 s `ping` included) arrived for 45 s; `online` and the tab becoming visible reopen at
 *   once; after an error the reopen backs off 1, 2, 4, 8, 16, 30 s (±20% jitter).
 * - Status: `live` once the server said hello; `connecting` while reopening; `offline` after
 *   30 s without a connection (the status line and the slower fallback polls read it).
 *
 * No runes here, so the module is unit-tested in Node; `LiveStatus.svelte` mirrors the status
 * into `$state` through `onStatus`. Stores subscribe with `onLive(topics, fn)`.
 */
import { parseChange, type LiveChange, type Topic } from './topics';

export type { LiveChange, Topic } from './topics';

export const WATCHDOG_MS = 45_000;
export const OFFLINE_NOTICE_MS = 30_000;
export const BACKOFF_MAX_MS = 30_000;
/** A connection must stay up this long before the backoff starts over (RACE-5). */
export const STABLE_MS = 20_000;
/** Visible again after this long without a message: reopen rather than trust the socket. */
const STALE_ON_VISIBLE_MS = 30_000;

export type LiveStatus = 'live' | 'connecting' | 'offline';

/** The reconnect delay after `attempt` failures in a row: 1 s doubling to 30 s, ±20%. */
export function backoffMs(attempt: number, rand: () => number): number {
	const base = Math.min(1000 * 2 ** Math.max(0, attempt), BACKOFF_MAX_MS);
	return Math.round(base * (0.8 + 0.4 * rand()));
}

export interface LiveHandlers {
	onChanges(c: LiveChange[]): void;
	onReset(): void;
	onAccess(): void;
	onSignedOut(): void;
}

/** The part of `EventSource` used here (a fake in tests). */
export interface EventSourceLike {
	addEventListener(type: string, fn: (e: { data: string; lastEventId: string }) => void): void;
	close(): void;
}

export interface LiveEnv {
	EventSource: new (url: string, init?: { withCredentials?: boolean }) => EventSourceLike;
	win: EventTarget;
	doc: EventTarget & { visibilityState: string };
	rand: () => number;
	url: string;
}

// ---------------------------------------------------------------------------------------------
// Module state shared by the tab: the status and the store subscriptions.
// ---------------------------------------------------------------------------------------------

let status: LiveStatus = 'connecting';
let running = 0;
const statusListeners = new Set<(s: LiveStatus) => void>();
type LiveListener = (changes: LiveChange[], reset: boolean) => void;
const liveListeners = new Set<{ topics: Set<Topic>; fn: LiveListener }>();

function setStatus(s: LiveStatus) {
	if (s === status) return;
	status = s;
	for (const fn of statusListeners) fn(s);
}

/** The status now. */
export function liveStatus(): LiveStatus {
	return status;
}

/** Whether a live stream runs and has not been down for 30 s (fallback polls slow down). */
export function isLiveHealthy(): boolean {
	return running > 0 && status !== 'offline';
}

/** Hear status changes; returns the unsubscribe. */
export function onStatus(fn: (s: LiveStatus) => void): () => void {
	statusListeners.add(fn);
	return () => statusListeners.delete(fn);
}

/** For stores: `fn` gets each batch's changes of these topics, and `([], true)` after a
 *  `reset` (refetch everything you hold). Returns the unsubscribe. */
export function onLive(topics: Topic[], fn: LiveListener): () => void {
	const entry = { topics: new Set(topics), fn };
	liveListeners.add(entry);
	return () => liveListeners.delete(entry);
}

/** Hand a batch to the stores (the invalidator calls this for every batch). */
export function dispatchChanges(changes: LiveChange[]) {
	for (const l of [...liveListeners]) {
		const mine = changes.filter((c) => l.topics.has(c.t));
		if (mine.length > 0) l.fn(mine, false);
	}
}

/** After a `reset`: every store refetches what it holds. */
export function dispatchReset() {
	for (const l of [...liveListeners]) l.fn([], true);
}

// ---------------------------------------------------------------------------------------------
// The connection
// ---------------------------------------------------------------------------------------------

function browserEnv(): LiveEnv {
	return {
		EventSource: EventSource as unknown as LiveEnv['EventSource'],
		win: window,
		doc: document,
		rand: Math.random,
		url: '/api/live'
	};
}

export function startLive(
	h: LiveHandlers,
	envOverrides: Partial<LiveEnv> = {}
): { stop(): void; readonly status: LiveStatus } {
	const env: LiveEnv = { ...(typeof window === 'undefined' ? ({} as LiveEnv) : browserEnv()), ...envOverrides };
	let es: EventSourceLike | null = null;
	let cursor: string | null = null;
	let attempt = 0;
	let batch: LiveChange[] = [];
	let lastHeard = Date.now();
	let watchdog: ReturnType<typeof setTimeout> | null = null;
	let retry: ReturnType<typeof setTimeout> | null = null;
	let offline: ReturnType<typeof setTimeout> | null = null;
	let stable: ReturnType<typeof setTimeout> | null = null;
	/** The server closed this stream for a newer one of the same person: no automatic reconnect. */
	let replaced = false;
	let stopped = false;
	running += 1;
	setStatus('connecting');

	const clear = (t: ReturnType<typeof setTimeout> | null) => {
		if (t) clearTimeout(t);
		return null;
	};

	function heard() {
		lastHeard = Date.now();
		watchdog = clear(watchdog);
		watchdog = setTimeout(() => reopen(), WATCHDOG_MS);
	}

	function connected() {
		// The backoff starts over only once the connection has held for a while: a stream the
		// server keeps closing (an 11th tab) must not reconnect every second for ever.
		stable = clear(stable);
		stable = setTimeout(() => (attempt = 0), STABLE_MS);
		offline = clear(offline);
		setStatus('live');
	}

	function disconnected() {
		if (status === 'live') setStatus('connecting');
		offline ??= setTimeout(() => {
			offline = null;
			setStatus('offline');
		}, OFFLINE_NOTICE_MS);
	}

	function close() {
		stable = clear(stable);
		es?.close();
		es = null;
		watchdog = clear(watchdog);
		batch = [];
	}

	function open() {
		if (stopped) return;
		retry = clear(retry);
		replaced = false;
		close();
		const url = cursor ? `${env.url}?after=${encodeURIComponent(cursor)}` : env.url;
		const source = new env.EventSource(url, { withCredentials: true });
		es = source;
		heard();
		const mine = (fn: (e: { data: string; lastEventId: string }) => void) => (e: { data: string; lastEventId: string }) => {
			if (es !== source || stopped) return;
			heard();
			fn(e);
		};
		source.addEventListener(
			'hello',
			mine((e) => {
				// QA-1: the stream's starting point is a cursor too: a tab that never saw a
				// `sync` resumes from here instead of starting over without one.
				try {
					const c = (JSON.parse(e.data) as { cursor?: unknown }).cursor;
					if (typeof c === 'string' && c) cursor = c;
				} catch {
					/* an unreadable hello keeps the cursor we had */
				}
				connected();
			})
		);
		source.addEventListener('ping', mine(() => {}));
		source.addEventListener(
			'change',
			mine((e) => {
				const c = parseChange(e.data);
				if (c) batch.push(c);
			})
		);
		source.addEventListener(
			'sync',
			mine((e) => {
				if (e.lastEventId) cursor = e.lastEventId;
				const done = batch;
				batch = [];
				if (done.length > 0) h.onChanges(done);
			})
		);
		source.addEventListener(
			'reset',
			mine((e) => {
				if (e.lastEventId) cursor = e.lastEventId;
				batch = [];
				h.onReset();
			})
		);
		source.addEventListener('access', mine(() => h.onAccess()));
		source.addEventListener(
			'signed_out',
			mine(() => {
				stop();
				h.onSignedOut();
			})
		);
		source.addEventListener(
			'replaced',
			mine(() => {
				replaced = true;
			})
		);
		source.addEventListener('error', () => {
			if (es !== source || stopped) return;
			// Take reconnection into our own hands (EventSource would retry with its own timing
			// and give up for good on some errors).
			close();
			disconnected();
			// Replaced by another tab: it comes back when this one is looked at again.
			if (replaced) return;
			retry = setTimeout(() => open(), backoffMs(attempt, env.rand));
			attempt += 1;
		});
	}

	/** Reopen now (watchdog, network back, tab visible). */
	function reopen() {
		if (stopped) return;
		disconnected();
		open();
	}

	const onOnline = () => {
		attempt = 0;
		reopen();
	};
	const onVisible = () => {
		if (env.doc.visibilityState !== 'visible') return;
		if (replaced || status !== 'live' || !es || Date.now() - lastHeard > STALE_ON_VISIBLE_MS) {
			attempt = 0;
			reopen();
		}
	};
	env.win.addEventListener('online', onOnline);
	env.doc.addEventListener('visibilitychange', onVisible);

	function stop() {
		if (stopped) return;
		stopped = true;
		close();
		retry = clear(retry);
		offline = clear(offline);
		stable = clear(stable);
		env.win.removeEventListener('online', onOnline);
		env.doc.removeEventListener('visibilitychange', onVisible);
		running -= 1;
	}

	open();
	return {
		stop,
		get status() {
			return status;
		}
	};
}
