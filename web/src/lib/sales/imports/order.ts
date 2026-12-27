/** Moving a list up or down (from the row menu), and the groups of the lists page. */
import { marketLabel, repsForMarket, type Market, type MarketRep } from '../market';
import { n } from './counts';

/** Where the page shows a list: the calling order, "Used up" or "Archived" (the API's `section`). */
export type ListSection = 'order' | 'used_up' | 'archived';

/** The lists by group, each in the server's order (priority, then name). A list the API sent
 *  without a section (an older server) is in the order. */
export function groups<T extends { section?: ListSection | null }>(lists: T[]): { order: T[]; usedUp: T[]; archived: T[] } {
	return {
		order: lists.filter((l) => !l.section || l.section === 'order'),
		usedUp: lists.filter((l) => l.section === 'used_up'),
		archived: lists.filter((l) => l.section === 'archived')
	};
}

/** The whole order (every list, used-up and archived ones too) with lists `a` and `b` swapped:
 *  the arrows swap two lists of the calling order and leave every other list in its slot, so a
 *  used-up list comes back where it was. Unchanged when either is missing. */
export function swapIn<T>(all: T[], a: T, b: T): T[] {
	const i = all.indexOf(a);
	const j = all.indexOf(b);
	if (i < 0 || j < 0 || i === j) return all;
	const out = all.slice();
	out[i] = b;
	out[j] = a;
	return out;
}

/** The whole order with `id` first, above every list (used-up and archived ones too, so none of
 *  them comes back above it). Unchanged when it is first already or missing. */
export function toTop<T>(all: T[], id: T): T[] {
	const i = all.indexOf(id);
	if (i <= 0) return all;
	return [id, ...all.slice(0, i), ...all.slice(i + 1)];
}

/** People, filtered to one list (the people page's own filter, so the address can be shared). */
export function listPeopleHref(id: string): string {
	return `/sales/people?f=${encodeURIComponent(`list:any_of:${id}`)}`;
}

/** "34 of 120 fresh left": the leads the top-up can still hand out, of the list's people. */
export function freshLine(fresh: number, people: number): string {
	return `${n(fresh)} of ${n(people)} fresh left`;
}

/** `ids` with the one at `index` moved by `delta` places (-1 up, +1 down); unchanged at an end. */
export function move<T>(ids: T[], index: number, delta: -1 | 1): T[] {
	const to = index + delta;
	if (index < 0 || index >= ids.length || to < 0 || to >= ids.length) return ids;
	const out = ids.slice();
	const [item] = out.splice(index, 1);
	out.splice(to, 0, item);
	return out;
}

// ---- Markets (22 Dec 2026) ----

/** The line under a list's name: its market first, then the counts. */
export function listDetail(l: {
	market?: Market | null;
	other_market?: number;
	people: number;
	called: number;
	meetings: number;
}): string {
	// "Waiting for an SDR" counted closed, do-not-contact, parked and numberless leads too: the
	// fresh count beside it says what is really left (27 Dec 2026).
	const counts = `${n(l.people)} ${l.people === 1 ? 'person' : 'people'}, ${n(l.called)} called, ${n(l.meetings)} in meetings`;
	const other = l.other_market ? `, ${n(l.other_market)} of another market` : '';
	return `${l.market ? `${marketLabel(l.market)} · ` : ''}${counts}${other}`;
}

/** Who may take the worked leads of a list that moves to `market`: its SDRs, then the sales
 *  manager and Admins. */
export function takersFor<T extends MarketRep>(reps: T[], market: Market): T[] {
	return repsForMarket(reps.filter((r) => r.is_lead || r.market === market), market);
}

/** What "Change market" sends: the leads move when the box is ticked; `to` only when somebody
 *  must be chosen for the leads already worked. */
export function listMarketBody(market: Market, leads: number, moveLeads: boolean, askWho: number, to: string): { market: Market; move_leads: boolean; to: string | null } {
	const move = leads === 0 || moveLeads;
	return { market, move_leads: move, to: move && askWho > 0 && to ? to : null };
}

/** What Save says when the choice cannot be saved: nothing chosen, or the list's own market. */
export function listMarketProblem(chosen: Market | '', current: Market | null | undefined): string {
	if (!chosen) return 'Choose a market.';
	if (current && chosen === current) return `Choose the other market: this list is ${marketLabel(current)} now.`;
	return '';
}

/** "12 leads never called go back to the International fresh pool." (the dry run's `to_pool`). */
export function toPoolLine(count: number, market: Market): string {
	if (count <= 0) return '';
	return `${n(count)} ${count === 1 ? 'lead never called goes' : 'leads never called go'} back to the ${marketLabel(market)} fresh pool.`;
}

/** "3 stay with their SDR." (the dry run's `kept`: closed, at the meeting stage, or with an SDR
 *  who works the new market or the sales manager). */
export function keptLine(count: number | null | undefined): string {
	if (!count || count <= 0) return '';
	return `${n(count)} ${count === 1 ? 'stays' : 'stay'} with their SDR.`;
}
