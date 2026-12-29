/**
 * The team board's words and rules (design §9.4). Pure, so they are tested without a page.
 */
import type { components } from '$lib/api/schema';
import { marketLabel, type Market } from '../market';

export type BoardRep = components['schemas']['BoardRep'];
export type BoardResponse = components['schemas']['BoardResponse'];
export type Alert = components['schemas']['Alert'];
/** With "Behind on calls" (UX review 7.1); the schema catches up at the next gen:api. */
export type RepFlag = components['schemas']['RepFlag'] | 'behind_on_calls';

const FLAG_WORDS: Record<RepFlag, string> = {
	behind_on_calls: 'Behind on calls',
	pickup_far_below_team: 'Pick-up rate far below team',
	behind_on_follow_ups: 'Behind on next actions'
};

/** What the server may add to a row (optional: the page degrades quietly without them). */
export type BoardRepExtra = {
	/** The rep's newest call. */
	last_call_at?: string | null;
	/** How many calls they should have made by now, for the hour. */
	expected_called_by_now?: number | null;
	/** People they own who are not closed. */
	open_leads?: number;
	/** Everyone they own, closed included (what "Move their leads to…" moves), and their companies. */
	owned_people?: number;
	owned_companies?: number;
	/** The sales lead, or an Admin who takes leads. */
	is_lead?: boolean;
	/** Of today's calls: started with the Call button, and logged by hand (D11, 23 Dec). */
	dials_via_portal_today?: number;
	dials_by_hand_today?: number;
	/** Leads they closed as No number found this week by taking away the last number (D13). */
	no_number_closes_week?: number;
	/** Their qualified leads whose last calls all went unanswered (sdr #5). */
	qualified_unanswered?: number;
};

/** Today's calls, split (D11, the owner, 23 Dec): "14 calls today: 12 logged by hand, 2 with the
 *  Call button". The Call button is a press of "Call from my phone" (or the portal's calling);
 *  logged by hand is Log outcome or a status set by hand (round 5, sdr #2). The server's field
 *  names (`dials_via_portal_today`) stay as they were. '' before the first call, or when the
 *  server does not say. */
export function dialsLine(rep: { dials_today?: number } & BoardRepExtra): string {
	const n = rep.dials_today ?? 0;
	if (n === 0 || rep.dials_by_hand_today == null || rep.dials_via_portal_today == null) return '';
	return `${n} ${n === 1 ? 'call' : 'calls'} today: ${rep.dials_by_hand_today} logged by hand, ${rep.dials_via_portal_today} with the Call button`;
}

/** "12 people called": the different people behind today's calls, in words only (the meter and
 *  "18 of 50" count calls, as Today and My numbers do; round 6, 2.2). '' before the first call,
 *  and when the people are as many as the calls (round 7, 3.4: "3 of 50" beside "3 people
 *  called" says nothing new), as Today's `peopleCalledLine`. */
export function peopleLine(rep: { called_today?: number; dials_today?: number }): string {
	const n = rep.called_today ?? 0;
	if (n === 0 || n === rep.dials_today) return '';
	return `${n} ${n === 1 ? 'person' : 'people'} called`;
}

/** "2 leads closed this week for no number" (D13: removing a lead's last number closes it). */
export function closesLine(rep: BoardRepExtra): string {
	const n = rep.no_number_closes_week ?? 0;
	if (n === 0) return '';
	return `${n} ${n === 1 ? 'lead' : 'leads'} closed this week for no number`;
}

/** "2 qualified leads with every call unanswered" (sdr #5): theirs of the board's alert. */
export function unansweredLine(rep: BoardRepExtra): string {
	const n = rep.qualified_unanswered ?? 0;
	if (n === 0) return '';
	return `${n} qualified ${n === 1 ? 'lead' : 'leads'} with every call unanswered`;
}

type Check = Pick<BoardRep, 'away_today'> & { flags: readonly string[]; dials_today?: number } & Pick<BoardRepExtra, 'expected_called_by_now'>;

/** Made fewer calls than expected by now (flagged or not): never "On track" then. */
export function underExpected(rep: { dials_today?: number; expected_called_by_now?: number | null }): boolean {
	return rep.expected_called_by_now != null && (rep.dials_today ?? 0) < rep.expected_called_by_now;
}

/** What the Check column says: "On track", "Away today", or the flags in words. "On track" is only
 *  said of a rep who has made calls and is not under what is expected by now (UX review 7.1). */
export function checkText(rep: Check): string {
	if (rep.away_today) return 'Away today';
	if (rep.flags.length === 0) {
		if (rep.dials_today === 0) return 'Nothing flagged';
		return underExpected(rep) ? 'A little behind' : 'On track';
	}
	return rep.flags
		.map((f, i) => {
			const word = FLAG_WORDS[f as RepFlag] ?? f;
			return i === 0 ? word : word.charAt(0).toLowerCase() + word.slice(1);
		})
		.join(', ');
}

/** The colour of the Check pill: nothing wrong, away or not known, or something to look at. */
export function checkKind(rep: Check): 'done' | 'neutral' | 'at_risk' {
	if (rep.away_today) return 'neutral';
	if (rep.flags.length === 0) return rep.dials_today === 0 || underExpected(rep) ? 'neutral' : 'done';
	return 'at_risk';
}

/** The reason under a Check pill, in numbers: why a flag is raised, or that nothing has been called yet. */
export function checkReason(
	rep: Pick<BoardRep, 'away_today' | 'pickup_rate_3d' | 'team_pickup_rate_3d' | 'late_follow_ups' | 'target' | 'dials_today'> & { flags: readonly string[] } & BoardRepExtra
): string {
	if (rep.away_today) return '';
	const out: string[] = [];
	if (rep.flags.includes('pickup_far_below_team')) {
		out.push(`Pick-up rate ${percent(rep.pickup_rate_3d)} against the team's ${percent(rep.team_pickup_rate_3d)}`);
	}
	if (rep.flags.includes('behind_on_follow_ups')) {
		out.push(`${rep.late_follow_ups} late next action${rep.late_follow_ups === 1 ? '' : 's'}`);
	}
	if (rep.flags.length === 0 && rep.dials_today === 0) out.push('No calls yet today');
	if (rep.expected_called_by_now != null && rep.dials_today < rep.expected_called_by_now) {
		// The Called column beside it has the calls and the target.
		out.push(`${rep.expected_called_by_now} expected by now`);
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

/** How far a rep is through the day's target of calls, 0 to 100 (the bar under "Called"). */
export function calledPercent(rep: Pick<BoardRep, 'dials_today' | 'target'>): number {
	if (rep.target <= 0) return 0;
	return Math.min(100, Math.round((rep.dials_today / rep.target) * 100));
}

/** Where "expected by now" falls on the Called bar, 0 to 100; null when nothing is expected. */
export function expectedPercent(rep: Pick<BoardRep, 'target'> & BoardRepExtra): number | null {
	if (rep.expected_called_by_now == null || rep.target <= 0) return null;
	return Math.min(100, Math.round((rep.expected_called_by_now / rep.target) * 100));
}

/** The Pick-up rate column's name, with its window: "Pick-up rate (last 3 days)". */
export function pickupHeading(days: number | null | undefined): string {
	const n = days ?? 3;
	return `Pick-up rate (last ${n === 1 ? 'day' : `${n} days`})`;
}

/** "41 of 50": calls made against the day's target of calls (round 6, 2.2). */
export function calledText(rep: Pick<BoardRep, 'dials_today' | 'target'>): string {
	return `${rep.dials_today} of ${rep.target}`;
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
	rep: Pick<BoardRep, 'dials_today' | 'target' | 'pickup_rate_3d' | 'meetings_week'>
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

/** What "Move their leads to…" will do, in numbers (UX review 6.4): "Ravi owns 38 people at 11
 *  companies." then "Asha gets about 19, Rina about 19." People are split evenly, one by one. */
export function handOverLines(
	leaving: string,
	owned: { people: number; companies: number } | null,
	to: string[]
): { owns: string; split: string } {
	if (!owned) return { owns: '', split: '' };
	const people = owned.people === 1 ? '1 person' : `${owned.people} people`;
	const at = owned.companies === 0 ? '' : ` at ${owned.companies === 1 ? '1 company' : `${owned.companies} companies`}`;
	const owns = owned.people === 0 ? `${leaving} owns nobody now, so nothing will move.` : `${leaving} owns ${people}${at}.`;
	if (owned.people === 0 || to.length === 0) return { owns, split: '' };
	if (to.length === 1) return { owns, split: `${to[0]} gets all ${owned.people}.` };
	const each = Math.floor(owned.people / to.length);
	const extra = owned.people % to.length;
	const word = extra === 0 ? '' : 'about ';
	const parts = to.map((name, i) => `${name} gets ${word}${each + (i < extra ? 1 : 0)}`);
	const list = parts.length === 2 ? parts.join(' and ') : `${parts.slice(0, -1).join(', ')} and ${parts[parts.length - 1]}`;
	return { owns, split: `${list}.` };
}

/** The board's groups: India, International, then no market; empty groups are left out and the
 *  server's order is kept inside each. */
export function groupByMarket<T extends { market?: Market | null }>(reps: T[]): { market: Market | null; label: string; reps: T[] }[] {
	return (['india', 'international', null] as const)
		.map((market) => ({ market, label: marketLabel(market), reps: reps.filter((r) => (r.market ?? null) === market) }))
		.filter((g) => g.reps.length > 0);
}

/** SDRs with no market: they get no hand-out. The sales manager and Admins may have none. */
export function sdrsWithoutMarket<T extends { is_lead?: boolean; market?: Market | null }>(reps: T[]): T[] {
	return reps.filter((r) => !r.is_lead && !r.market);
}

/** Leads whose number or country does not fit their market. */
export function misfitLine(n: number): string {
	return n === 1 ? '1 lead has a number or country outside its market.' : `${n} leads have a number or country outside their market.`;
}

export type FreshPool = components['schemas']['FreshPool'];

/** One market's fresh pool on the Team board: "India: 240 fresh leads, 60 a day". */
export function poolLine(p: FreshPool): string {
	const leads = `${p.left} fresh ${p.left === 1 ? 'lead' : 'leads'}`;
	return `${marketLabel(p.market ?? null)}: ${leads}${p.daily_target > 0 ? `, ${p.daily_target} a day` : ''}`;
}

/** The pools in market order (India, then International). */
export function poolsInOrder(pools: FreshPool[] | null | undefined): FreshPool[] {
	const rank = (m: FreshPool['market']) => (m === 'india' ? 0 : m === 'international' ? 1 : 2);
	return [...(pools ?? [])].sort((a, b) => rank(a.market) - rank(b.market));
}

/** "2 SDRs have Lead preferences outside their market: Ravi Rep, Rina Rep" (kept from before
 *  markets, for the sales manager to decide); '' when none. */
export function outsidePrefsLine(refs: { name: string }[] | null | undefined): string {
	const list = refs ?? [];
	if (list.length === 0) return '';
	const who = list.map((r) => r.name).join(', ');
	return list.length === 1 ? `1 SDR has Lead preferences outside their market: ${who}` : `${list.length} SDRs have Lead preferences outside their market: ${who}`;
}
