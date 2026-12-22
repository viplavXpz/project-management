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
