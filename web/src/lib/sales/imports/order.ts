/** Moving a list up or down (from the row menu). */
import { marketLabel, repsForMarket, type Market, type MarketRep } from '../market';
import { n } from './counts';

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
	unassigned: number;
	called: number;
	meetings: number;
}): string {
	const counts = `${n(l.people)} ${l.people === 1 ? 'person' : 'people'}, ${n(l.unassigned)} waiting for an SDR, ${n(l.called)} called, ${n(l.meetings)} in meetings`;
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
