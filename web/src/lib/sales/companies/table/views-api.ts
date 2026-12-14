/**
 * The saved views of a table (contract 6), over the endpoints. The previous API has none: a
 * missing endpoint (404) reads as "no views", and the page then offers no view switcher.
 */
import { api, sendJson } from '$lib/api/client';
import type { View, ViewRow } from '$lib/ui/table/view';
import { toDocument } from '$lib/ui/table/view';
import { refusalText } from './columns';

export interface ViewsAnswer {
	views: ViewRow[];
	team: ViewRow[];
	last_view_id: string | null;
	team_start_id: string | null;
}

/** A refused or failed call: `message` is the sentence to show. */
export class ApiFail extends Error {
	code: string | null;
	status: number;
	constructor(status: number, code: string | null, message: string) {
		super(message);
		this.status = status;
		this.code = code;
	}
}

/** Read a failed answer into an `ApiFail` with the contract's sentence. */
export async function failOf(res: Response): Promise<ApiFail> {
	let code: string | null = null;
	let message: string | null = null;
	try {
		const body = (await res.json()) as { code?: string; error?: string; message?: string };
		code = body.code ?? body.error ?? null;
		message = body.message ?? null;
	} catch {
		/* no body */
	}
	return new ApiFail(res.status, code, refusalText(code, message));
}

const TABLE = 'companies';

/** The person's views. Null only where the server has none (the previous API answers 404: not an
 *  error, nothing is logged; the page's load calls this on the server). Any other failure throws
 *  an `ApiFail` with its sentence, so the page shows an error and never mistakes it for the old server. */
export async function loadViews(fetchFn: typeof fetch, cookie?: string | null): Promise<ViewsAnswer | null> {
	const res = await api(fetchFn, `/api/sales/views?table=${TABLE}`, { cookie });
	if (res.status === 404) return null;
	if (!res.ok) throw await failOf(res);
	return (await res.json()) as ViewsAnswer;
}

async function row(res: Response): Promise<ViewRow> {
	if (!res.ok) throw await failOf(res);
	return (await res.json()) as ViewRow;
}

export const createView = async (name: string, view: View, team = false): Promise<ViewRow> =>
	row(await sendJson(fetch, 'POST', '/api/sales/views', { table: TABLE, name, view: toDocument(view), team }));

export const saveView = async (id: string, view: View): Promise<ViewRow> => row(await sendJson(fetch, 'PATCH', `/api/sales/views/${id}`, { view: toDocument(view) }));

export const patchView = async (id: string, body: { name?: string; team?: boolean; starts_here?: boolean }): Promise<ViewRow> =>
	row(await sendJson(fetch, 'PATCH', `/api/sales/views/${id}`, body));

export async function deleteView(id: string): Promise<void> {
	const res = await sendJson(fetch, 'DELETE', `/api/sales/views/${id}`);
	if (!res.ok) throw await failOf(res);
}

/** Remember the view the person picked (not on every change). Failing to is not worth a message. */
export async function putLast(viewId: string | null): Promise<void> {
	try {
		await sendJson(fetch, 'PUT', '/api/sales/views/last', { table: TABLE, view_id: viewId });
	} catch {
		/* the next visit starts on another view; nothing is lost */
	}
}
