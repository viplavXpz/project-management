/** The Team page's row menu. Pure, so the unit tests run it. */
import type { MenuEntry } from '$lib/ui/types';
import { repHref } from '../lead/board';
import { marketLabel, type Market } from '../market';

/** Who may cover or take over: another person of the same market, or the sales manager or an
 *  Admin with no market. Anyone when the person covered has no market. */
export function sameMarket<T extends { user_id: string; market?: Market | null; is_lead?: boolean }>(
	reps: T[],
	person: { user_id: string; market?: Market | null }
): T[] {
	return reps.filter(
		(r) => r.user_id !== person.user_id && (!person.market || r.market === person.market || (!r.market && !!r.is_lead))
	);
}

/** Said when that leaves nobody. */
export function nobodyElseText(market: Market | null | undefined): string {
	return market ? `Nobody else works ${marketLabel(market)}.` : 'Nobody else is in sales.';
}

/** The leads a hand-over left behind, by market; '' when none stayed. */
export function keptText(kept: { market: Market; people: number }[]): string {
	return kept
		.filter((k) => k.people > 0)
		.map((k) => `${k.people} ${marketLabel(k.market)} ${k.people === 1 ? 'lead' : 'leads'} stayed: nobody chosen works ${marketLabel(k.market)}.`)
		.join(' ');
}

/**
 * The "…" menu of a row on the Team page: cover for leave, move their leads, open their day.
 * The same three for every person; sales roles are changed in Settings > People, never here.
 */
export function teamMenu(
	rep: { rep_id: string; name: string },
	act: { cover: (repId: string) => void; move: (repId: string) => void }
): MenuEntry[] {
	return [
		{ label: 'Cover for leave', onselect: () => act.cover(rep.rep_id) },
		{ label: 'Move their leads to…', onselect: () => act.move(rep.rep_id) },
		{ label: 'Open their day', href: repHref(rep) }
	];
}

// ---- Move their leads to… by market (22 Dec 2026) -------------------------------------------

type Taker = { user_id: string; name: string; market?: Market | null; is_lead?: boolean };

/** One market of the leaver's book: how many leads, and who may take them (that market's SDRs,
 *  then the sales manager and Admins, who take any market; an SDR with no market takes none). */
export interface HandOverGroup<T extends Taker> {
	market: Market;
	people: number;
	takers: T[];
}

/** The leaver's book by market, from the dry run's `kept` (every market they hold leads in),
 *  India first. */
export function handOverGroups<T extends Taker>(book: { market: Market; people: number }[], reps: T[], leavingId: string): HandOverGroup<T>[] {
	const order = (m: Market) => (m === 'india' ? 0 : 1);
	return book
		.filter((b) => b.people > 0)
		.sort((a, b) => order(a.market) - order(b.market))
		.map((b) => ({
			market: b.market,
			people: b.people,
			takers: reps
				.filter((r) => r.user_id !== leavingId && (r.market === b.market || (!!r.is_lead && !r.market)))
				.sort((x, y) => Number(!!x.is_lead) - Number(!!y.is_lead) || x.name.localeCompare(y.name))
		}));
}

/** What happens to one market's leads with the takers chosen for it (in the order sent, as the
 *  server splits them: evenly, lead by lead, the first ones getting one more): "India: Rina Rep
 *  gets all 12.", "International: Tom gets 2 and Lata gets 1.", "International: nobody chosen,
 *  so the 3 leads stay with Ravi." */
export function groupSplitText<T extends Taker>(g: HandOverGroup<T>, chosen: string[], leaving: string): string {
	const names = g.takers.filter((t) => chosen.includes(t.user_id)).map((t) => t.name);
	const label = marketLabel(g.market);
	const leads = g.people === 1 ? 'the lead stays' : `the ${g.people} leads stay`;
	if (names.length === 0) return `${label}: nobody chosen, so ${leads} with ${leaving}.`;
	if (names.length === 1) return `${label}: ${names[0]} gets ${g.people === 1 ? 'it' : `all ${g.people}`}.`;
	const each = Math.floor(g.people / names.length);
	const extra = g.people % names.length;
	const parts = names.map((n, i) => `${n} gets ${each + (i < extra ? 1 : 0)}`);
	const list = parts.length === 2 ? parts.join(' and ') : `${parts.slice(0, -1).join(', ')} and ${parts[parts.length - 1]}`;
	return `${label}: ${list}.`;
}

/** The body's takers per market, each group in the order its takers are listed. */
export function byMarketBody<T extends Taker>(groups: HandOverGroup<T>[], chosen: Partial<Record<Market, string[]>>): { india: string[]; international: string[] } {
	const of = (m: Market) => {
		const g = groups.find((x) => x.market === m);
		const ids = chosen[m] ?? [];
		return g ? g.takers.filter((t) => ids.includes(t.user_id)).map((t) => t.user_id) : [];
	};
	return { india: of('india'), international: of('international') };
}

/** "Ravi holds 12 India leads and 3 International leads." */
export function bookText(leaving: string, groups: { market: Market; people: number }[]): string {
	if (groups.length === 0) return `${leaving} holds no leads now, so nothing will move.`;
	const part = (g: { market: Market; people: number }) => `${g.people} ${marketLabel(g.market)} ${g.people === 1 ? 'lead' : 'leads'}`;
	const parts = groups.map(part);
	return `${leaving} holds ${parts.length === 1 ? parts[0] : `${parts.slice(0, -1).join(', ')} and ${parts.at(-1)}`}.`;
}
