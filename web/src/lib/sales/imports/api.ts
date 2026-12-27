/** Calls of the imports screens (the browser's `fetch`; the server loads use `api` directly). */

import { api, postJson, sendJson } from '$lib/api/client';
import type { components } from '$lib/api/schema';
import type { Market } from '../market';
import { NETWORK_ERROR } from '$lib/ui/mutate.svelte';
import { IMPORT_MESSAGES } from './messages';
import type { Counts, Decision, ImportPreview, ImportRecount, Mapping } from './types';

type Fetch = typeof fetch;
type ListMarketBody = components['schemas']['ListMarketBody'];

/** Codes the shared sentences do not have yet (round 6, 5.6). */
const MORE_MESSAGES: Record<string, string> = {
	too_many_columns: 'This file has more than 200 columns. Keep only the columns you need, then try again.'
};

/** A refusal as a plain sentence. */
export async function refusal(res: Response): Promise<string> {
	let code = '';
	try {
		code = ((await res.json()) as { error?: string }).error ?? '';
	} catch {
		// Not JSON: the generic sentence below.
	}
	if (code && IMPORT_MESSAGES[code]) return IMPORT_MESSAGES[code];
	if (code && MORE_MESSAGES[code]) return MORE_MESSAGES[code];
	if (res.status === 404) return 'This is no longer there. Reload the page.';
	if (res.status === 401) return 'Your session has ended. Please sign in again.';
	return 'Something went wrong. Try again.';
}

/** Run a call and answer its JSON, or a plain sentence when it failed. */
export async function result<T>(call: () => Promise<Response>): Promise<{ ok: true; data: T } | { ok: false; message: string }> {
	try {
		const res = await call();
		if (!res.ok) return { ok: false, message: await refusal(res) };
		return { ok: true, data: (await res.json()) as T };
	} catch {
		return { ok: false, message: NETWORK_ERROR };
	}
}

export const previewFile = (f: Fetch, file: File) =>
	api(f, `/api/sales/imports/preview?file_name=${encodeURIComponent(file.name)}`, {
		method: 'POST',
		headers: { 'content-type': 'application/octet-stream' },
		body: file
	});

export const previewApollo = (f: Fetch, apolloListId: string) =>
	postJson(f, '/api/sales/imports/preview', { apollo_list_id: apolloListId });

/** An Apollo list's preview, once read (`202` and the contacts read so far until then). */
export const apolloPreview = (f: Fetch, token: string) => api(f, `/api/sales/imports/${token}/preview`);

type ImportStaging = components['schemas']['ImportStaging'];

/** How often the preview is asked for while Apollo's list is read. */
export const APOLLO_POLL_MS = 1500;

/**
 * How long the count of contacts read may stay the same before the page stops waiting (round 6,
 * 5.1): 3 minutes. A long list goes on for as long as it keeps growing; the server stops a reading
 * nobody asked after for 2 minutes.
 */
export const APOLLO_STALL_MS = 3 * 60 * 1000;

/** How many asks in a row may fail on a passing error (502, 503, 504, no answer) before the wait ends (round 6, 5.2). */
export const APOLLO_POLL_RETRIES = 4;

/** A remembered reading older than this is gone on the server (an unstarted preview is cleared after a day). */
export const APOLLO_KEEP_MS = 24 * 60 * 60 * 1000;

/** Said when nothing more of the list arrived for {@link APOLLO_STALL_MS}. */
export const APOLLO_TOO_LONG = 'Apollo has sent nothing more of this list for 3 minutes. Try again later, or import it as a file.';

/** Said when the server stopped a reading nobody was waiting for (the page was left). */
export const APOLLO_ABANDONED = 'The reading stopped because nobody was on this page. Check the list again.';

/** Answers that pass: asked again a little later, the reading kept (round 6, 5.2). */
const PASSING = new Set([502, 503, 504]);

/** The reading of an Apollo list this browser is waiting for, kept so a return to the page goes on with it. */
export interface ApolloReading {
	list: string;
	token: string;
	/** When it was first asked for (ms): kept across returns to the page (round 6, 5.1). */
	started: number;
}

/** Storage may be missing or blocked: then nothing is remembered. */
export interface SmallStore {
	getItem(key: string): string | null;
	setItem(key: string, value: string): void;
	removeItem(key: string): void;
}

const READING_KEY = 'xp:sales:apollo-reading';

function store(): SmallStore | null {
	try {
		return typeof localStorage === 'undefined' ? null : localStorage;
	} catch {
		return null;
	}
}

/** The Apollo reading this browser was waiting for when the page was left, if any (none once older than a day). */
export function rememberedReading(s: SmallStore | null = store(), now: number = Date.now()): ApolloReading | null {
	try {
		const raw: unknown = JSON.parse(s?.getItem(READING_KEY) ?? 'null');
		if (typeof raw !== 'object' || raw === null) return null;
		const { list, token, started } = raw as Record<string, unknown>;
		if (typeof list !== 'string' || typeof token !== 'string' || !list || !token) return null;
		const at = typeof started === 'number' && Number.isFinite(started) ? started : now;
		if (now - at > APOLLO_KEEP_MS) {
			s?.removeItem(READING_KEY);
			return null;
		}
		return { list, token, started: at };
	} catch {
		return null;
	}
}

/** Remember the reading being waited for (`null`: none any more). */
export function rememberReading(r: ApolloReading | null, s: SmallStore | null = store()): void {
	try {
		if (r) s?.setItem(READING_KEY, JSON.stringify(r));
		else s?.removeItem(READING_KEY);
	} catch {
		// Full or blocked: a return to the page simply starts afresh.
	}
}

/**
 * The reading to go on with when the imports page opens (round 6, 5.1): the remembered one, or
 * none. With Apollo not set up it is forgotten, so it is never asked after.
 */
export function readingToResume(apolloSetUp: boolean | null, s: SmallStore | null = store(), now: number = Date.now()): ApolloReading | null {
	const r = rememberedReading(s, now);
	if (r && apolloSetUp === false) {
		rememberReading(null, s);
		return null;
	}
	return r;
}

/**
 * What `readApolloList` tells its token to (`remember`): the reading of `list`, with its first
 * start time kept, while `live()` (a reading the person stopped waiting for is not remembered
 * again by a late answer).
 */
export function keepReading(list: string, started: number, live: () => boolean = () => true, s: SmallStore | null = store()): (token: string | null) => void {
	return (token) => {
		if (live()) rememberReading(token ? { list, token, started } : null, s);
	};
}

/** What else `readApolloList` may be given. */
export interface ReadOptions {
	/** Go on waiting for this reading (a return to the page) instead of asking for a new one. */
	token?: string;
	/** Told the reading's token while it runs, and `null` once it is over (ready, failed or given up). */
	remember?: (token: string | null) => void;
	/** Stop waiting once the contacts read have not grown for this long (default {@link APOLLO_STALL_MS}). */
	stallMs?: number;
	/** Failed asks in a row tried again (default {@link APOLLO_POLL_RETRIES}). */
	retries?: number;
	/** The time in ms (tests). */
	now?: () => number;
}

/** A refusal while waiting for a reading: its code, and a plain sentence. */
async function readingRefusal(res: Response): Promise<{ code: string; message: string }> {
	const code = await res
		.clone()
		.json()
		.then((b: { error?: string }) => b.error ?? '')
		.catch(() => '');
	return { code, message: code === 'preview_abandoned' ? APOLLO_ABANDONED : await refusal(res) };
}

/**
 * Read an Apollo list into a preview (round 4, 9.6): the server answers `202` with a token and
 * reads the list in the background (a long list took longer than one request may), so the
 * preview is asked for every `pollMs` until it is ready, or the reading failed. `progress` gets
 * the contacts read so far. `stopped` ends the wait early (the person left the page, or stopped
 * waiting); the reading's token stays remembered then, so a return goes on with it (round 5, 5.1).
 *
 * Round 6: the wait goes on for as long as the count grows, and ends once it has stayed the same
 * for {@link APOLLO_STALL_MS} (5.1). An ask that fails on a passing error (502, 503, 504, no
 * answer) is tried again a little later, the token kept (5.2). A remembered reading the server has
 * cleared, or stopped while nobody waited, is forgotten quietly (5.1).
 */
export async function readApolloList(
	f: Fetch,
	apolloListId: string,
	progress: (rows: number) => void = () => {},
	pollMs = APOLLO_POLL_MS,
	stopped: () => boolean = () => false,
	opts: ReadOptions = {}
): Promise<{ ok: true; data: ImportPreview } | { ok: false; message: string }> {
	const remember = opts.remember ?? (() => {});
	const now = opts.now ?? (() => Date.now());
	const stallMs = opts.stallMs ?? APOLLO_STALL_MS;
	const retries = opts.retries ?? APOLLO_POLL_RETRIES;
	const resumed = !!opts.token;
	const pause = (ms: number) => new Promise((r) => setTimeout(r, ms));
	let token = opts.token ?? '';
	let rows = -1;
	let grewAt = now();
	let failed = 0;
	try {
		let res: Response | null = null;
		if (!resumed) {
			res = await previewApollo(f, apolloListId);
			if (!res.ok) {
				remember(null);
				return { ok: false, message: (await readingRefusal(res)).message };
			}
		}
		for (;;) {
			if (!res) {
				let asked: Response | null = null;
				try {
					asked = await apolloPreview(f, token);
				} catch {
					// No answer: a passing error, as below.
				}
				if (!asked || PASSING.has(asked.status)) {
					failed += 1;
					if (now() - grewAt >= stallMs) {
						remember(null);
						return { ok: false, message: APOLLO_TOO_LONG };
					}
					// Out of tries: the reading stays remembered, so a return goes on with it.
					if (failed > retries) return { ok: false, message: asked ? (await readingRefusal(asked)).message : NETWORK_ERROR };
					await pause(pollMs * 2 ** failed);
					if (stopped()) return { ok: false, message: '' };
					continue;
				}
				failed = 0;
				if (!asked.ok) {
					remember(null);
					const why = await readingRefusal(asked);
					// A remembered reading that is gone (cleared after a day), or that the server stopped
					// while nobody was on the page: start afresh, quietly.
					if (resumed && (asked.status === 404 || why.code === 'preview_abandoned')) return { ok: false, message: '' };
					return { ok: false, message: why.message };
				}
				res = asked;
			}
			if (res.status !== 202) {
				remember(null);
				return { ok: true, data: (await res.json()) as ImportPreview };
			}
			const staging = (await res.json()) as ImportStaging;
			token = staging.token;
			remember(token);
			progress(staging.rows);
			if (staging.rows > rows) {
				rows = staging.rows;
				grewAt = now();
			} else if (now() - grewAt >= stallMs) {
				remember(null);
				return { ok: false, message: APOLLO_TOO_LONG };
			}
			await pause(pollMs);
			if (stopped()) return { ok: false, message: '' };
			res = null;
		}
	} catch {
		return { ok: false, message: NETWORK_ERROR };
	}
}

/** A row with no mobile is always left out (the owner, 23 Dec): there is no switch to keep it. */
export const recount = (f: Fetch, token: string, mapping: Mapping | null) =>
	postJson(f, `/api/sales/imports/${token}/recount`, { mapping });

export const startImport = (
	f: Fetch,
	token: string,
	listName: string,
	mapping: Mapping | null,
	market: Market
) =>
	postJson(f, '/api/sales/imports', {
		token,
		list_name: listName.trim() || null,
		mapping,
		market
	});

/** Change a list's market (with `dry_run`, only count what would happen). */
export const setListMarket = (f: Fetch, id: string, body: ListMarketBody) =>
	postJson(f, `/api/sales/lists/${id}/market`, body);

export const undoImport = (f: Fetch, id: string) =>
	postJson(f, `/api/sales/imports/${id}/undo`, {});

export const decideRow = (f: Fetch, id: string, n: number, decision: Decision) =>
	postJson(f, `/api/sales/imports/${id}/review/${n}`, { decision });

export const closeSafe = (f: Fetch, id: string) =>
	postJson(f, `/api/sales/imports/${id}/review/close-safe`, {});

export const saveOrder = (f: Fetch, ids: string[]) =>
	sendJson(f, 'PUT', '/api/sales/lists/order', { ids });

export const renameList = (f: Fetch, id: string, name: string) =>
	sendJson(f, 'PATCH', `/api/sales/lists/${id}`, { name });

/** Archive a list (`true`), or bring it back to its place (`false`). */
export const archiveList = (f: Fetch, id: string, archived: boolean) =>
	postJson(f, `/api/sales/lists/${id}/${archived ? 'archive' : 'unarchive'}`, {});

export type { Counts, ImportPreview, ImportRecount };
