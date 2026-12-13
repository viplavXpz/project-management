/**
 * What the People table asks the server, and what it says back in words. Pure (no `$app`, no
 * fetch), so it runs in the unit tests.
 *
 * Three jobs:
 * - Old links. `?status=CB`, `?lane=working`, `?country=IN`, `?owner_id=`, `?follow_up=late`,
 *   `?list_id=`, `?unassigned=true`, `?parked=true` open as the matching filters (contract 2.4),
 *   so Find, the team board's "late" link and bookmarks keep working.
 * - An old server. Until the API is restarted with the new grammar it ignores `f` and `sort`:
 *   `toLegacyQuery` turns the same filters into the old parameters it does understand.
 * - Words. The sentences the table says for a move, a company change and a refusal.
 */
import {
	type View,
	type ViewFilter,
	type ViewSort,
	NONE,
	filterToken,
	fromAddress,
	toAddress
} from '$lib/ui/table/view';

/** The address's own say over a saved view: its sort and filters, or nothing at all. */
export interface AddressSay {
	sort: ViewSort | null | undefined;
	filters: ViewFilter[] | undefined;
}

const FOLLOW_UPS = ['late', 'today', 'future', 'none'];

/** The new filters an old address means. `canSeeAll` is false for a rep, who has no Owner column. */
export function oldAddressFilters(params: URLSearchParams, today: string, canSeeAll: boolean): ViewFilter[] {
	const out: ViewFilter[] = [];
	const one = (key: string) => (params.get(key) ?? '').trim();
	if (one('status')) out.push({ column: 'status', cond: 'any_of', values: [one('status')] });
	if (one('lane')) out.push({ column: 'stage', cond: 'any_of', values: [one('lane')] });
	if (one('country')) out.push({ column: 'country', cond: 'any_of', values: [one('country').toUpperCase()] });
	if (canSeeAll && one('owner_id')) out.push({ column: 'owner', cond: 'any_of', values: [one('owner_id')] });
	if (canSeeAll && one('unassigned') === 'true') out.push({ column: 'owner', cond: 'empty', values: [] });
	const fu = one('follow_up');
	if (FOLLOW_UPS.includes(fu)) {
		if (fu === 'late' || fu === 'today') out.push({ column: 'follow_up', cond: fu, values: [] });
		else if (fu === 'none') out.push({ column: 'follow_up', cond: 'empty', values: [] });
		else out.push({ column: 'follow_up', cond: 'after', values: [today] });
	}
	if (one('list_id')) out.push({ column: 'list', cond: 'any_of', values: [one('list_id')] });
	if (one('parked') === 'true') out.push({ column: 'parked', cond: 'yes', values: [] });
	if (one('parked') === 'false') out.push({ column: 'parked', cond: 'no', values: [] });
	return out;
}

/** What an address says as a whole: its `sort` and `f` and any old parameters, as filters. Says
 *  nothing (`filters` undefined) when the address has none, so the saved view still applies. */
export function addressSay(params: URLSearchParams, today: string, canSeeAll: boolean): AddressSay {
	const say = fromAddress(params);
	const old = oldAddressFilters(params, today, canSeeAll);
	if (!old.length) return say;
	return { sort: say.sort, filters: [...(say.filters ?? []), ...old] };
}

/** For `clean`: a filter that came from the address (an old link, a shared `f=`) keeps a value that is not offered: it matches nobody and its chip reads the code. */
export function addressKeeper(say: Pick<AddressSay, 'filters'>): (filter: ViewFilter) => boolean {
	const own = new Set((say.filters ?? []).map(filterToken));
	return (f) => own.has(filterToken(f));
}

/** The address's search words (`q`), at most 100 characters as the server takes. */
export const searchOf = (params: URLSearchParams): string => (params.get('q') ?? '').trim().slice(0, 100);

/** The query string the table asks with: the view's sort and filters, then the search. No cursor, no limit. */
export function peopleQuery(view: Pick<View, 'sort' | 'filters'>, q: string): string {
	const p = toAddress(view);
	if (q.trim()) p.set('q', q.trim());
	return p.toString();
}

/** The address of the page for a view: sort, filters and search; old parameters are never written back. */
export const pageAddress = peopleQuery;

// ---- An old server -----------------------------------------------------------------------------

/**
 * The same question in the old grammar. `f` and `sort` are dropped; each filter the old API had a
 * parameter for becomes it; the rest come back in `unsupported` (the page says they are not
 * applied yet, instead of showing unfiltered rows under a chip).
 */
export function toLegacyQuery(query: string, today: string): { query: string; unsupported: ViewFilter[] } {
	const src = new URLSearchParams(query);
	const out = new URLSearchParams();
	const q = src.get('q');
	if (q) out.set('q', q);
	const unsupported: ViewFilter[] = [];
	for (const token of src.getAll('f')) {
		const f = tokenToFilter(token);
		if (!f) continue;
		if (!legacyParam(f, out, today)) unsupported.push(f);
	}
	return { query: out.toString(), unsupported };
}

function tokenToFilter(token: string): ViewFilter | null {
	const parts = token.split(':');
	if (parts.length < 2 || !parts[0] || !parts[1]) return null;
	const rest = parts.slice(2).join(':');
	const values = rest
		? rest.split(',').map((v) => {
				try {
					return decodeURIComponent(v);
				} catch {
					return v;
				}
			})
		: [];
	return { column: parts[0], cond: parts[1], values };
}

/** Put one filter into the old parameters. False when the old API cannot say it (or already has that parameter). */
function legacyParam(f: ViewFilter, out: URLSearchParams, today: string): boolean {
	const set = (key: string, value: string): boolean => {
		if (out.has(key)) return false;
		out.set(key, value);
		return true;
	};
	const single = f.cond === 'any_of' && f.values.length === 1 && f.values[0] !== NONE ? f.values[0] : null;
	switch (f.column) {
		case 'status':
			return single !== null && set('status', single);
		case 'stage':
			return single !== null && set('lane', single);
		case 'country':
			return single !== null && set('country', single);
		case 'owner':
			if (single !== null) return set('owner_id', single);
			return (f.cond === 'empty' || (f.cond === 'any_of' && f.values.length === 1 && f.values[0] === NONE)) && set('unassigned', 'true');
		case 'list':
			return single !== null && set('list_id', single);
		case 'parked':
			return (f.cond === 'yes' || f.cond === 'no') && set('parked', f.cond === 'yes' ? 'true' : 'false');
		case 'follow_up':
			if (f.cond === 'late' || f.cond === 'today') return set('follow_up', f.cond);
			if (f.cond === 'empty') return set('follow_up', 'none');
			if (f.cond === 'after' && f.values[0] === today) return set('follow_up', 'future');
			return false;
		default:
			return false;
	}
}

/** "2 filters are not applied yet: the server has not been updated." (an old server only). */
export function legacyNote(unsupported: ViewFilter[]): string {
	if (!unsupported.length) return '';
	const n = unsupported.length;
	return `${n} ${n === 1 ? 'filter is' : 'filters are'} not applied yet: this server has not been updated for it.`;
}

// ---- Words -------------------------------------------------------------------------------------

/** "Moves 4 people at Brightleaf to Rina". `people` counts the person and their colleagues. */
export function ownerMoveSentence(people: number, company: string | null, to: string | null): string {
	const who = `${people} ${people === 1 ? 'person' : 'people'}`;
	const where = company ? `${who} at ${company}` : who;
	return `Moves ${where} to ${to ?? 'nobody (unassigned)'}`;
}

/** The bulk version, from a dry run: several companies are named (the first two) and counted. */
export function bulkOwnerSentence(
	changed: number,
	companies: { name: string; people: number }[],
	companiesMoved: number,
	to: string | null
): string {
	if (companies.length === 1 && companiesMoved <= 1) return ownerMoveSentence(Math.max(changed, companies[0].people), companies[0].name, to);
	const who = `${changed} ${changed === 1 ? 'person' : 'people'}`;
	const dest = to ?? 'nobody (unassigned)';
	if (companiesMoved === 0) return `Moves ${who} to ${dest}`;
	const names = companies.slice(0, 2).map((c) => c.name).join(', ');
	const more = companiesMoved > 2 ? ` and ${companiesMoved - 2} more` : '';
	return `Moves ${who} to ${dest}, with ${companiesMoved === 1 ? 'their company' : `${companiesMoved} companies`} (${names}${more})`;
}

/** Amendment R1: choosing a company another rep owns moves the lead to that rep; said before saving. */
export function companyMoveSentence(person: string, ownerNow: string | null, companyOwner: string | null, company: string): string | null {
	// A company nobody owns leaves the lead unassigned.
	if (!companyOwner) return ownerNow ? `${person} becomes unassigned, because ${company} has no owner` : null;
	if (companyOwner === ownerNow) return null;
	return `${person} moves to ${companyOwner}, who owns ${company}`;
}

/** The plain sentences for what the server refuses with (contract section 9). */
export const TABLE_MESSAGES: Record<string, string> = {
	invalid_filter: 'That filter is not valid, so it was left off. Remove it or change it and try again.',
	invalid_sort: 'That column cannot be sorted.',
	too_many: 'That is more than 1,000 people. Narrow the filter first, then try again.',
	nothing_selected: 'Nothing is selected.',
	invalid_change: 'That change could not be made. Reload the page and try again.',
	invalid_columns: 'One of the columns cannot be downloaded.',
	forbidden: 'You do not have the right to do that.',
	not_found: 'That is not there any more.',
	stale: 'This changed while you were looking. It has been reloaded; try again.',
	follow_up_date_required: 'This status needs a follow-up date.',
	meeting_time_required: 'A meeting needs a time.',
	reason_required: 'Choose why it is not going ahead.',
	onboard_instead: 'Company onboarded is set by onboarding the company.',
	not_a_rep: 'That person does not take leads.',
	invalid_name: 'That is not a valid name.',
	invalid_email: 'That is not a valid email address.',
	invalid_country: 'That is not a valid country.',
	invalid_job_title: 'That is not a valid job title.',
	invalid_linkedin_url: 'That is not a valid LinkedIn address.',
	too_many_views: 'You already have 30 views here. Delete one first.',
	invalid_view: 'That view could not be saved.',
	name_taken: 'You already have a view with that name.',
	undo_expired: 'It is too late to undo that (a day has passed).',
	changed_since: 'Some of these people changed since, so nothing was put back.',
	already_undone: 'That was already undone.',
	with_sales_team: 'This company is already with the sales team. Ask the sales lead.',
	duplicate: 'You already have this person.',
	phone_exists: 'This number is already on the person.',
	invalid_phone: 'Enter a phone number.'
};

/** The sentence for a refused request: the server's own `message`, else the table's, else `fallback`. */
export function refusalSentence(body: unknown, fallback = 'That could not be saved. Try again.'): string {
	if (body && typeof body === 'object') {
		const b = body as { message?: unknown; code?: unknown; error?: unknown };
		if (typeof b.message === 'string' && b.message.trim()) return b.message;
		const code = typeof b.code === 'string' ? b.code : typeof b.error === 'string' ? b.error : '';
		if (code && TABLE_MESSAGES[code]) return TABLE_MESSAGES[code];
	}
	return fallback;
}

// ---- Bulk --------------------------------------------------------------------------------------

export type BulkChange =
	| { kind: 'status'; code: string; follow_up_on?: string | null; follow_up_time?: string | null; meeting_at?: string | null; meeting_remarks?: string | null; lost_reason?: string | null }
	| { kind: 'follow_up'; follow_up_on: string | null; follow_up_time: string | null }
	| { kind: 'owner'; user_id: string | null }
	| { kind: 'list'; list_id: string | null };

/** The change a Bulk field and value mean. `value` is what the field's picker gave: a status body,
 *  a day or null, a user id or '' (nobody), a list id or ''. */
export function bulkChange(field: string, value: unknown): BulkChange {
	switch (field) {
		case 'status':
			return { kind: 'status', ...(value as { code: string }) };
		case 'follow_up':
			return { kind: 'follow_up', follow_up_on: value ? String(value) : null, follow_up_time: null };
		case 'owner':
			return { kind: 'owner', user_id: value ? String(value) : null };
		default:
			return { kind: 'list', list_id: value ? String(value) : null };
	}
}

/** The request's target: the ticked ids, or every row matching the view (same `f` and `q`; the old parameters are not accepted). */
export function bulkTarget(ids: string[], allMatching: boolean, view: Pick<View, 'filters'>, q: string): { ids: string[] } | { all_matching: { f: string[]; q?: string } } {
	if (!allMatching) return { ids };
	const all_matching: { f: string[]; q?: string } = { f: view.filters.map(filterToken) };
	if (q.trim()) all_matching.q = q.trim();
	return { all_matching };
}

// ---- Export ------------------------------------------------------------------------------------

/** The CSV download for what the table shows: same sort, filters and search, and the shown columns in order. */
export function exportHref(view: Pick<View, 'sort' | 'filters' | 'columns'>, q: string): string {
	const p = new URLSearchParams(peopleQuery(view, q));
	p.set('columns', view.columns.map((c) => c.id).filter((id) => id !== 'their_time').join(','));
	return `/api/sales/people/export?${p.toString()}`;
}
