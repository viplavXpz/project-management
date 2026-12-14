/**
 * The saved views of the People table (contract 6), over the endpoints. The previous API has
 * none: a missing endpoint reads as "no views", and the page then draws no view switcher and asks
 * the server in the old parameters.
 */
import { api, sendJson } from '$lib/api/client';
import { type View, type ViewRow, toDocument } from '$lib/ui/table/view';
import { refusalSentence } from './query';

export interface ViewsAnswer {
	views: ViewRow[];
	team: ViewRow[];
	last_view_id: string | null;
	team_start_id: string | null;
}

const TABLE = 'people';

/** A refused view call: `message` is the sentence to show. */
export class ViewFail extends Error {}

/** The person's views, or null where the server has none (the previous API). */
export async function loadViews(fetchFn: typeof fetch, cookie?: string | null): Promise<ViewsAnswer | null> {
	let res: Response;
	try {
		res = await api(fetchFn, `/api/sales/views?table=${TABLE}`, { cookie });
	} catch {
		throw new ViewFail('The saved views could not be read. Try again.');
	}
	// Only "not there" means the previous server; any other failure is a failure.
	if (res.status === 404) return null;
	if (!res.ok) throw new ViewFail('The saved views could not be read. Try again.');
	return (await res.json()) as ViewsAnswer;
}

async function row(res: Response): Promise<ViewRow> {
	if (!res.ok) throw new ViewFail(refusalSentence(await res.json().catch(() => null)));
	return (await res.json()) as ViewRow;
}

export const createView = async (name: string, view: View, team = false): Promise<ViewRow> =>
	row(await sendJson(fetch, 'POST', '/api/sales/views', { table: TABLE, name, view: toDocument(view), team }));

export const saveView = async (id: string, view: View): Promise<ViewRow> => row(await sendJson(fetch, 'PATCH', `/api/sales/views/${id}`, { view: toDocument(view) }));

export const patchView = async (id: string, body: { name?: string; team?: boolean; starts_here?: boolean }): Promise<ViewRow> =>
	row(await sendJson(fetch, 'PATCH', `/api/sales/views/${id}`, body));

export async function deleteView(id: string): Promise<void> {
	const res = await sendJson(fetch, 'DELETE', `/api/sales/views/${id}`);
	if (!res.ok) throw new ViewFail(refusalSentence(await res.json().catch(() => null)));
}

/** Remember the view the person picked (not on every change). Failing to is not worth a message. */
export async function putLast(viewId: string | null): Promise<void> {
	try {
		await sendJson(fetch, 'PUT', '/api/sales/views/last', { table: TABLE, view_id: viewId });
	} catch {
		/* the next visit starts on another view; nothing is lost */
	}
}
