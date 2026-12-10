/**
 * The team board's words and rules (design §9.4). Pure, so they are tested without a page.
 */
import type { components } from '$lib/api/schema';

export type BoardRep = components['schemas']['BoardRep'];
export type BoardResponse = components['schemas']['BoardResponse'];
export type Alert = components['schemas']['Alert'];
export type RepFlag = components['schemas']['RepFlag'];

const FLAG_WORDS: Record<RepFlag, string> = {
	pickup_far_below_team: 'Pick-up far below team',
	behind_on_follow_ups: 'Behind on follow-ups'
};

/** What the Check column says: "On track", "Away today", or the flags in words. */
export function checkText(rep: Pick<BoardRep, 'flags' | 'away_today'>): string {
	if (rep.away_today) return 'Away today';
	if (rep.flags.length === 0) return 'On track';
	return rep.flags
		.map((f, i) => {
			const word = FLAG_WORDS[f] ?? f;
			return i === 0 ? word : word.charAt(0).toLowerCase() + word.slice(1);
		})
		.join(', ');
}

/** The colour of the Check pill: nothing wrong, away, or something to look at. */
export function checkKind(rep: Pick<BoardRep, 'flags' | 'away_today'>): 'done' | 'neutral' | 'at_risk' {
	if (rep.away_today) return 'neutral';
	return rep.flags.length === 0 ? 'done' : 'at_risk';
}

/** "41 of 50". */
export function calledText(rep: Pick<BoardRep, 'called_today' | 'target'>): string {
	return `${rep.called_today} of ${rep.target}`;
}

/** A rate between 0 and 1 as "12%"; "No calls" when nothing was dialled. */
export function percent(rate: number, dials = 1): string {
	return dials === 0 ? '–' : `${Math.round(rate * 100)}%`;
}

/** Where clicking a rep goes: their day, as they see it (read-only for the lead). */
export function repHref(rep: Pick<BoardRep, 'rep_id'>): string {
	return `/sales/today?rep=${rep.rep_id}`;
}

/** "Called 41 of 50 · Picked up 12%, team 10% · 2 meetings this week": a rep's day in a line. */
export function repDetail(
	rep: Pick<BoardRep, 'called_today' | 'target' | 'pickup_rate_3d' | 'team_pickup_rate_3d' | 'meetings_week'>
): string {
	const meetings = `${rep.meetings_week} ${rep.meetings_week === 1 ? 'meeting' : 'meetings'} this week`;
	return [`Called ${calledText(rep)}`, `Picked up ${percent(rep.pickup_rate_3d)}, team ${percent(rep.team_pickup_rate_3d)}`, meetings].join(' · ');
}

/** "Behind on follow-ups" leads here: that rep's people whose follow-up is late. */
export function lateListHref(rep: Pick<BoardRep, 'rep_id'>): string {
	return `/sales/people?owner_id=${rep.rep_id}&follow_up=late`;
}

/** The board refetches on a live hint, but at most once in this long. */
export const REFETCH_EVERY_MS = 10_000;

/**
 * Runs `fn` for the first hint at once and then at most once every `every` ms: hints that come
 * in between are folded into one run at the end of the wait.
 */
export function makeThrottle(
	fn: () => void,
	every: number,
	clock: {
		now: () => number;
		setTimeout: (f: () => void, ms: number) => unknown;
	} = { now: () => Date.now(), setTimeout: (f, ms) => setTimeout(f, ms) }
): () => void {
	let last = -Infinity;
	let waiting = false;
	return () => {
		const since = clock.now() - last;
		if (since >= every) {
			last = clock.now();
			fn();
		} else if (!waiting) {
			waiting = true;
			clock.setTimeout(() => {
				waiting = false;
				last = clock.now();
				fn();
			}, every - since);
		}
	};
}
