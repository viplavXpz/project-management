/** Calls of the imports screens (the browser's `fetch`; the server loads use `api` directly). */

import { api, postJson, sendJson } from '$lib/api/client';
import type { components } from '$lib/api/schema';
import type { Market } from '../market';
import { NETWORK_ERROR } from '$lib/ui/mutate.svelte';
import { IMPORT_MESSAGES } from './messages';
import type { Counts, Decision, ImportPreview, ImportRecount, Mapping } from './types';

type Fetch = typeof fetch;
type ListMarketBody = components['schemas']['ListMarketBody'];

/** A refusal as a plain sentence. */
export async function refusal(res: Response): Promise<string> {
	let code = '';
	try {
		code = ((await res.json()) as { error?: string }).error ?? '';
	} catch {
		// Not JSON: the generic sentence below.
	}
	if (code && IMPORT_MESSAGES[code]) return IMPORT_MESSAGES[code];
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

/** How long the page waits for Apollo's list before it gives up (round 5, 5.1): about 15 minutes. */
export const APOLLO_GIVE_UP_MS = 15 * 60 * 1000;

/** Said when the wait for Apollo's list ran out. */
export const APOLLO_TOO_LONG = 'Apollo is taking too long to read this list. Try again later, or import it as a file.';

/** Said when the server stopped a reading nobody was waiting for (the page was left). */
export const APOLLO_ABANDONED = 'The reading stopped because nobody was on this page. Check the list again.';

/** The reading of an Apollo list this browser is waiting for, kept so a return to the page goes on with it. */
export interface ApolloReading {
	list: string;
	token: string;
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

/** The Apollo reading this browser was waiting for when the page was left, if any. */
export function rememberedReading(s: SmallStore | null = store()): ApolloReading | null {
	try {
		const raw: unknown = JSON.parse(s?.getItem(READING_KEY) ?? 'null');
		if (typeof raw !== 'object' || raw === null) return null;
		const { list, token } = raw as Record<string, unknown>;
		return typeof list === 'string' && typeof token === 'string' && list && token ? { list, token } : null;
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

/** What else `readApolloList` may be given. */
export interface ReadOptions {
	/** Go on waiting for this reading (a return to the page) instead of asking for a new one. */
	token?: string;
	/** Told the reading's token while it runs, and `null` once it is over (ready, failed or given up). */
	remember?: (token: string | null) => void;
	/** Give up after this long (default {@link APOLLO_GIVE_UP_MS}). */
	giveUpMs?: number;
	/** The time in ms (tests). */
	now?: () => number;
}

/** A refusal while waiting for a reading, as a plain sentence. */
async function readingRefusal(res: Response): Promise<string> {
	const code = await res
		.clone()
		.json()
		.then((b: { error?: string }) => b.error ?? '')
		.catch(() => '');
	return code === 'preview_abandoned' ? APOLLO_ABANDONED : refusal(res);
}

/**
 * Read an Apollo list into a preview (round 4, 9.6): the server answers `202` with a token and
 * reads the list in the background (a long list took longer than one request may), so the
 * preview is asked for every `pollMs` until it is ready, or the reading failed. `progress` gets
 * the contacts read so far. `stopped` ends the wait early (the person left the page); the
 * reading's token stays remembered then, so a return goes on with it (round 5, 5.1). After
 * about 15 minutes of "still reading" the page gives up and says so.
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
	const giveUpMs = opts.giveUpMs ?? APOLLO_GIVE_UP_MS;
	const started = now();
	try {
		let res = opts.token ? await apolloPreview(f, opts.token) : await previewApollo(f, apolloListId);
		if (!res.ok) {
			remember(null);
			// A remembered reading that is gone (cleared after a day): start afresh, quietly.
			if (opts.token && res.status === 404) return { ok: false, message: '' };
			return { ok: false, message: await readingRefusal(res) };
		}
		while (res.status === 202) {
			const staging = (await res.json()) as ImportStaging;
			remember(staging.token);
			progress(staging.rows);
			if (now() - started >= giveUpMs) {
				remember(null);
				return { ok: false, message: APOLLO_TOO_LONG };
			}
			await new Promise((r) => setTimeout(r, pollMs));
			if (stopped()) return { ok: false, message: '' };
			res = await apolloPreview(f, staging.token);
			if (!res.ok) {
				remember(null);
				return { ok: false, message: await readingRefusal(res) };
			}
		}
		remember(null);
		return { ok: true, data: (await res.json()) as ImportPreview };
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

export type { Counts, ImportPreview, ImportRecount };
