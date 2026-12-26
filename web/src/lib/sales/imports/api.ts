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

/**
 * Read an Apollo list into a preview (round 4, 9.6): the server answers `202` with a token and
 * reads the list in the background (a long list took longer than one request may), so the
 * preview is asked for every `pollMs` until it is ready, or the reading failed. `progress` gets
 * the contacts read so far. `stopped` ends the wait early (the person left the page).
 */
export async function readApolloList(
	f: Fetch,
	apolloListId: string,
	progress: (rows: number) => void = () => {},
	pollMs = APOLLO_POLL_MS,
	stopped: () => boolean = () => false
): Promise<{ ok: true; data: ImportPreview } | { ok: false; message: string }> {
	try {
		let res = await previewApollo(f, apolloListId);
		if (!res.ok) return { ok: false, message: await refusal(res) };
		while (res.status === 202) {
			const staging = (await res.json()) as ImportStaging;
			progress(staging.rows);
			await new Promise((r) => setTimeout(r, pollMs));
			if (stopped()) return { ok: false, message: '' };
			res = await apolloPreview(f, staging.token);
			if (!res.ok) return { ok: false, message: await refusal(res) };
		}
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
