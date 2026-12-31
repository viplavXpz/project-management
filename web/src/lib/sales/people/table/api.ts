/**
 * The calls the People table makes, each through the endpoint the lead's page already uses (a
 * cell can do nothing the page cannot). A refusal throws `Error(sentence)`: the table puts the
 * value back and shows the sentence.
 */
import { api, postJson, sendJson } from '$lib/api/client';
import type { PersonDetail, SetStatusBody } from '../types';
import { Declined, isDeclined } from '$lib/ui/table/edit/saves.svelte';
import { toast } from '$lib/ui/toast.svelte';
import { bulkChange, refusalSentence } from './query';
import type { PersonRow } from './columns';
import { closedNoMobileText } from '../wrapup-form';
import { cancelMeeting } from '../meeting-cancel';
import { createMutator } from '$lib/ui/mutate.svelte';

export const SERVER_OLD = 'This change cannot be saved yet: the server has not been updated for it.';
const NETWORK = 'We could not reach the server. Check your connection and try again.';

/** The answer of a request that must have worked, or the sentence it was refused with. */
export async function expectOk<T>(run: () => Promise<Response>, fallback?: string): Promise<T> {
	let res: Response;
	try {
		res = await run();
	} catch (e) {
		if (isDeclined(e)) throw e;
		throw new Error(NETWORK);
	}
	if (res.ok) return (res.status === 204 ? undefined : await res.json().catch(() => undefined)) as T;
	throw new Error(refusalSentence(await res.json().catch(() => null), fallback));
}

/** The latest `updated_at` the table knows per person (a PATCH answer carries the next one). */
const stamps = new Map<string, string>();
/** People written through an endpoint whose answer has no `updated_at` (a move): read the person again before the next edit. */
const unknown = new Set<string>();

export function forgetStamp(id: string): void {
	stamps.delete(id);
	unknown.add(id);
}

async function stampOf(row: PersonRow): Promise<string> {
	const known = stamps.get(row.id);
	const mine = row.updated_at && !unknown.has(row.id) ? row.updated_at : undefined;
	// The newer of what a save answered and what the row says (a live refresh may have read a later one).
	if (known || mine) return known && mine ? (known > mine ? known : mine) : (known ?? mine)!;
	const d = await expectOk<PersonDetail>(() => api(fetch, `/api/sales/people/${row.id}`));
	unknown.delete(row.id);
	stamps.set(row.id, d.updated_at);
	return d.updated_at;
}

/** The fields of a person's answer that the table's row has too. */
const KEEP = [
	'updated_at', 'name', 'job_title', 'company_id', 'company_name', 'status', 'status_code', 'status_label', 'lane',
	'follow_up_on', 'follow_up_time', 'follow_up_action', 'waiting_for', 'owner_id', 'owner_name', 'sdr_id', 'sdr_name', 'main_phone', 'country', 'time_zone',
	'tries', 'parked', 'email', 'linkedin_url', 'location', 'list_id', 'list_name', 'data_source', 'do_not_contact',
	'whatsapp_opt_out', 'email_opt_out'
] as const;

/** The row's fields out of a person's answer. */
export function rowFields(answer: unknown): Partial<PersonRow> {
	const out: Record<string, unknown> = {};
	if (answer && typeof answer === 'object') {
		for (const k of KEEP) if (k in (answer as object)) out[k] = (answer as Record<string, unknown>)[k];
	}
	return out as Partial<PersonRow>;
}

/** An older server ignores a field it does not know and answers 200: say so instead of showing a save that did not happen. */
function savedAsAsked(fields: Record<string, unknown>, answer: Partial<PersonRow>): boolean {
	for (const k of ['follow_up_on', 'follow_up_time', 'list_id'] as const) {
		if (k in fields && (answer[k] ?? null) !== (fields[k] ?? null)) return false;
	}
	if ('company_id' in fields && (answer.company_id ?? null) !== (fields.company_id ?? null)) return false;
	if (typeof fields.company_name === 'string' && !answer.company_name) return false;
	return true;
}

/** `PATCH /api/sales/people/{id}` with the row's `updated_at`; answers the row's new fields. */
export async function patchPerson(row: PersonRow, fields: Record<string, unknown>): Promise<Partial<PersonRow>> {
	const updated_at = await stampOf(row);
	let res: Response;
	try {
		res = await sendJson(fetch, 'PATCH', `/api/sales/people/${row.id}`, { updated_at, ...fields });
	} catch {
		throw new Error(NETWORK);
	}
	const body = await res.json().catch(() => null);
	if (!res.ok) {
		if (res.status === 409) stamps.delete(row.id);
		throw new Error(refusalSentence(body));
	}
	const answer = rowFields(body);
	if (answer.updated_at) stamps.set(row.id, answer.updated_at);
	if (!savedAsAsked(fields, answer)) throw new Error(SERVER_OLD);
	return answer;
}

/** `POST /api/sales/people/{id}/status`: the same body and rules as the lead's page. Mail
 *  brochure or Meeting scheduled on a lead with no email (23 Dec) is refused with a link to the
 *  lead, where the outcome form asks for the email: the cell goes back without a second message. */
export async function postStatus(row: PersonRow, asked: SetStatusBody & { cancel_meeting_id?: string }): Promise<Partial<PersonRow>> {
	const { cancel_meeting_id, ...body } = asked;
	let res: Response;
	try {
		res = await postJson(fetch, `/api/sales/people/${row.id}/status`, body);
	} catch {
		throw new Error(NETWORK);
	}
	if (!res.ok) {
		const refusal = await res.json().catch(() => null);
		if ((refusal as { code?: string } | null)?.code === 'email_required') {
			toast(refusalSentence(refusal), { tone: 'error', link: { label: `Open ${row.name}`, href: `/sales/people/${row.id}` } });
			throw new Declined();
		}
		throw new Error(refusalSentence(refusal));
	}
	const detail = (await res.json().catch(() => undefined)) as PersonDetail | undefined;
	const answer = rowFields(detail);
	if (answer.updated_at) stamps.set(row.id, answer.updated_at);
	// An untouched lead with only office lines: the change closed it (the owner, 23 Dec).
	const closed = closedNoMobileText(detail);
	if (closed) toast(closed);
	if (cancel_meeting_id) await cancelMeeting(createMutator(), cancel_meeting_id);
	return answer;
}

/** The market question before one lead is given to `to` (a dry run of the same change, as bulk
 *  does): "This lead is India. Give it to Rina Rep (International)?", or null when there is none
 *  (or it cannot be asked: the move then asks itself). */
export async function marketQuestionFor(rowId: string, to: string | null): Promise<string | null> {
	if (!to) return null;
	try {
		const res = await postJson(fetch, '/api/sales/people/bulk', { ids: [rowId], change: bulkChange('owner', to), dry_run: true });
		if (!res.ok) return null;
		const d = (await res.json().catch(() => null)) as { other_market?: { message?: string } | null } | null;
		return d?.other_market?.message ?? null;
	} catch {
		return null;
	}
}

/** One lead whose market question was answered "Give it" in the cell's one confirm. */
const marketOk = new Map<string, string | null>();
/** The cell asked the market question and the person said yes: the move says so to the server. */
export function marketAnswered(rowId: string, to: string | null): void {
	marketOk.set(rowId, to);
}

/** `POST /api/sales/assign`: only the person moves; `to` null is the pool. Giving it to an SDR
 *  of the other market needs a yes: from the cell's confirm (`marketAnswered`), else asked now
 *  with the server's question (`askOtherMarket`, an undo for one). "No" is a quiet cancel
 *  (`Declined`): the cell goes back, with no error. */
export async function assignPerson(row: PersonRow, to: string | null, askOtherMarket: (question: string) => Promise<boolean>): Promise<void> {
	const answered = marketOk.has(row.id) && marketOk.get(row.id) === to;
	marketOk.delete(row.id);
	const send = (ok: boolean) => postJson(fetch, '/api/sales/assign', { person_ids: [row.id], company_ids: [], to, ...(ok ? { other_market_ok: true } : {}) });
	await expectOk(async () => {
		const res = await send(answered);
		if (res.status !== 409 || answered) return res;
		const body = (await res.clone().json().catch(() => null)) as { code?: string; message?: string } | null;
		if (body?.code !== 'other_market' || !body.message) return res;
		if (!(await askOtherMarket(body.message))) throw new Declined();
		return send(true);
	});
	forgetStamp(row.id);
}

/** The person's detail: numbers and colleagues (the Rep cell counts the leads who move). */
export const personDetail = (id: string) => expectOk<PersonDetail>(() => api(fetch, `/api/sales/people/${id}`));

/** A failed request as an `Error` with the sentence to show, the server's `code` and the HTTP status (Rows reads both to drop a stale cursor). */
export async function failOf(res: Response): Promise<Error & { code?: string; status: number }> {
	const body = (await res.json().catch(() => null)) as { code?: string; error?: string } | null;
	const e = new Error(refusalSentence(body, 'This could not be read. Try again.')) as Error & { code?: string; status: number };
	e.code = body?.code ?? body?.error;
	e.status = res.status;
	return e;
}
