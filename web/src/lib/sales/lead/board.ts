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

/** What the server may add to a row (optional: the page degrades quietly without them). */
export type BoardRepExtra = {
	/** The rep's newest call. */
	last_call_at?: string | null;
	/** How many people they should have called by now, for the hour. */
	expected_called_by_now?: number | null;
};

/** What the Check column says: "On track", "Away today", or the flags in words. "On track" is only
 *  said of a rep who has made calls: with none yet, nothing is flagged, but nothing is known either. */
export function checkText(rep: Pick<BoardRep, 'flags' | 'away_today'> & { dials_today?: number }): string {
	if (rep.away_today) return 'Away today';
	if (rep.flags.length === 0) return rep.dials_today === 0 ? 'Nothing flagged' : 'On track';
	return rep.flags
		.map((f, i) => {
			const word = FLAG_WORDS[f] ?? f;
			return i === 0 ? word : word.charAt(0).toLowerCase() + word.slice(1);
		})
		.join(', ');
}

/** The colour of the Check pill: nothing wrong, away, or something to look at. */
export function checkKind(rep: Pick<BoardRep, 'flags' | 'away_today'> & { dials_today?: number }): 'done' | 'neutral' | 'at_risk' {
	if (rep.away_today) return 'neutral';
	if (rep.flags.length === 0) return rep.dials_today === 0 ? 'neutral' : 'done';
	return 'at_risk';
}

/** The reason under a Check pill, in numbers: why a flag is raised, or that nothing has been called yet. */
export function checkReason(
	rep: Pick<BoardRep, 'flags' | 'away_today' | 'pickup_rate_3d' | 'team_pickup_rate_3d' | 'late_follow_ups' | 'called_today' | 'target' | 'dials_today'> & BoardRepExtra
): string {
	if (rep.away_today) return '';
	const out: string[] = [];
	if (rep.flags.includes('pickup_far_below_team')) {
		out.push(`Pick-up ${percent(rep.pickup_rate_3d)} against the team's ${percent(rep.team_pickup_rate_3d)}`);
	}
	if (rep.flags.includes('behind_on_follow_ups')) {
		out.push(`${rep.late_follow_ups} late follow-up${rep.late_follow_ups === 1 ? '' : 's'}`);
	}
	if (rep.flags.length === 0 && rep.dials_today === 0) out.push('No calls yet today');
	if (rep.expected_called_by_now != null && rep.called_today < rep.expected_called_by_now) {
		out.push(`${rep.called_today} of ${rep.target} called, ${rep.expected_called_by_now} expected by now`);
	}
	return out.join('. ');
}

/** "12 min ago", "3 h ago", "Yesterday"; empty when the server gave no time. */
export function lastCallText(at: string | null | undefined, now: Date = new Date()): string {
	if (!at) return '';
	const ms = now.getTime() - Date.parse(at);
	if (Number.isNaN(ms)) return '';
	const min = Math.floor(ms / 60_000);
	if (min < 1) return 'just now';
	if (min < 60) return `${min} min ago`;
	const h = Math.floor(min / 60);
	if (h < 24) return `${h} h ago`;
	const d = Math.floor(h / 24);
	return d === 1 ? 'yesterday' : `${d} days ago`;
}

/** How far a rep is through the day's target, 0 to 100 (the bar under "Called"). */
export function calledPercent(rep: Pick<BoardRep, 'called_today' | 'target'>): number {
	if (rep.target <= 0) return 0;
	return Math.min(100, Math.round((rep.called_today / rep.target) * 100));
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

/** The numbers of a rep's row, one per column: Called "18 of 50", Pick-up "12%" (the last three
 *  working days), Meetings "2" (this week). */
export function repColumns(
	rep: Pick<BoardRep, 'called_today' | 'target' | 'pickup_rate_3d' | 'meetings_week'>
): { called: string; pickup: string; meetings: string } {
	return { called: calledText(rep), pickup: percent(rep.pickup_rate_3d), meetings: String(rep.meetings_week) };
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
