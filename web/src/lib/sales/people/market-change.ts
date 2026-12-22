/** "Change market…" on a lead (22 Dec 2026): who can take a worked lead, and what is said after.
 *  Pure, so it runs in the unit tests. */
import type { Option } from '$lib/ui/types';
import { marketLabel, repWithMarket, repsForMarket, type Market, type MarketRep } from '../market';

/** Who may take a lead in its new market: that market's SDRs, then the sales manager and Admins. */
export function takerOptions(reps: MarketRep[], market: Market): Option[] {
	return repsForMarket(
		reps.filter((r) => r.is_lead || r.market === market),
		market
	).map((r) => ({ value: r.user_id, label: repWithMarket(r) }));
}

/** The toast after `POST /api/sales/people/{id}/market`, by its outcome. */
export function marketChangedText(outcome: string | undefined, market: Market, takerName: string | null): string {
	if (outcome === 'to_pool') return `Back in the ${marketLabel(market)} fresh pool`;
	if (outcome === 'given' && takerName) return `Given to ${takerName}`;
	return 'Market changed';
}
