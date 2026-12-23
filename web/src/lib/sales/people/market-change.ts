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

/** What will happen, from the dry run's outcome, said before "Change market": "Never called: it
 *  goes back to the International fresh pool". `to` is the new market, `from` the lead's now. */
export function outcomeText(outcome: string | null | undefined, from: Market | null, to: Market): string {
	switch (outcome) {
		case 'to_pool':
			return `Never called: it goes back to the ${marketLabel(to)} fresh pool.`;
		case 'stays':
			return 'Worked: it stays with its SDR.';
		case 'ask_who':
			return `Worked by an SDR of ${from ? marketLabel(from) : 'the other market'}: choose who in ${marketLabel(to)} takes it.`;
		case 'given':
			return 'Worked: it goes to the SDR you choose.';
		case 'unchanged':
			return `It is ${marketLabel(to)} already.`;
		default:
			return '';
	}
}

/** The refusals of `POST /api/sales/people/{id}/market`. */
export const MARKET_MESSAGES: Record<string, string> = {
	choose_sdr: 'Choose who takes this lead: it has been worked.',
	not_in_market: 'That person does not work that market. Choose another.'
};
