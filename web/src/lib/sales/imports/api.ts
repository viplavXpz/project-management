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

export const recount = (f: Fetch, token: string, mapping: Mapping | null, keepWithoutNumber: boolean) =>
	postJson(f, `/api/sales/imports/${token}/recount`, {
		mapping,
		keep_without_number: keepWithoutNumber
	});

export const startImport = (
	f: Fetch,
	token: string,
	listName: string,
	mapping: Mapping | null,
	keepWithoutNumber: boolean,
	market: Market
) =>
	postJson(f, '/api/sales/imports', {
		token,
		list_name: listName.trim() || null,
		mapping,
		keep_without_number: keepWithoutNumber,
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
