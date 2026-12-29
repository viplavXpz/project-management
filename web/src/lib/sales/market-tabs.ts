/**
 * The "India · N | International · N" tabs on Leads and Companies (29 Dec 2026), for who sees both
 * markets. The tab lives in its own `market=` address parameter, outside the saved view, and is
 * asked for through the table's existing `market` filter, so "Select all matching" and the CSV stay
 * inside the tab. Pure, so it runs in the unit tests.
 */
import { MARKETS, type Market } from '$lib/sales/market';
import { NONE, type ViewFilter, fromAddress } from '$lib/ui/table/view';

export type MarketTable = 'people' | 'companies';

const isMarket = (v: string | null | undefined): v is Market => v === 'india' || v === 'international';

/** The tab an address asks for: its `market=`, else an old `f=market:…` link's, else India. */
export function tabFromAddress(params: URLSearchParams): Market {
	const own = params.get('market');
	if (isMarket(own)) return own;
	const f = (fromAddress(params).filters ?? []).find((x) => x.column === 'market');
	const values = (f?.values ?? []).filter((v) => v !== NONE);
	const one = values.length === 1 && isMarket(values[0]) ? values[0] : null;
	if (one && f?.cond === 'any_of') return one;
	if (one && f?.cond === 'none_of') return MARKETS.find((m) => m !== one)!;
	return 'india';
}

/** The filters without any market condition: while tabbed, the tab alone says the market. */
export const withoutMarket = (filters: ViewFilter[]): ViewFilter[] => filters.filter((f) => f.column !== 'market');

/** What a tab asks for. A company with no lead has no market: it is listed under India. */
export function tabFilter(tab: Market, table: MarketTable): ViewFilter {
	const values = table === 'companies' && tab === 'india' ? [tab, NONE] : [tab];
	return { column: 'market', cond: 'any_of', values };
}

/** The view as the server is asked for it: with the tab's filter, when there are tabs. */
export function inTab<V extends { filters: ViewFilter[] }>(view: V, tab: Market | null, table: MarketTable): V {
	return tab ? { ...view, filters: [...withoutMarket(view.filters), tabFilter(tab, table)] } : view;
}

/** The page's own address: the query without the tab's filter, plus `market=` away from India. */
export function tabParam(tab: Market | null): string {
	return tab && tab !== 'india' ? `market=${tab}` : '';
}
