/**
 * The words of review rounds (Plan 4 Slice B, D4–D6, D34, D41): "Round 2 of 3", the extra-round
 * notice, "8 of 9 changes made" and one line per round in the round history, for each audience.
 * People read "rounds", never "cycles".
 */
import type { Channel, OnBehalfClient } from '$lib/project/types';
import { viaPhrase } from '$lib/project/history';

/** The next round as `GET …/round` answers it. */
export interface RoundNextView {
	number: number;
	limit: number;
	extra: boolean;
	/** The step, when each review step has its own rounds (0125). */
	step?: string | null;
}

/** What the record dialog says before recording (D6: a logged round at the limit). */
export function recordNotice(next: RoundNextView): string {
	if (next.extra) return 'This is an extra round: the client asked for it.';
	return `This becomes round ${next.number} of ${next.limit}${next.step ? ` on ${next.step}` : ''}.`;
}

const DAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

function utc(day: string): Date {
	const [y, m, d] = day.split('-').map(Number);
	return new Date(Date.UTC(y, (m ?? 1) - 1, d ?? 1));
}

/** "Thu 4 Dec" (a studio calendar day, never shifted by a zone). */
export function shortDay(day: string): string {
	const t = utc(day);
	return `${DAYS[t.getUTCDay()]} ${t.getUTCDate()} ${MONTHS[t.getUTCMonth()]}`;
}

/** "4 Dec". */
export function dayMonth(day: string): string {
	const t = utc(day);
	return `${t.getUTCDate()} ${MONTHS[t.getUTCMonth()]}`;
}

/** "agreed on a call, 2 Dec". */
export function agreedLine(o: { via: Channel; agreed_on: string }): string {
	return `agreed ${viaPhrase(o.via)}, ${dayMonth(o.agreed_on)}`;
}

/** What a round line needs (both audiences' round views fit it). */
export interface RoundLineRow {
	number: number;
	/** Client view: `{side, name?}`; studio view: pass `{side: 'client', name}` or `{side: 'studio'}`. */
	sent_by: { side: 'client'; name: string } | { side: 'studio' };
	arrived_on: string;
	feedback_due_on?: string | null;
	comment_count: number;
	approved_count: number;
	counted: boolean;
	not_counted_reason?: string | null;
	extra: boolean;
	extra_status?: 'pending' | 'approved' | 'declined' | 'withdrawn' | null;
	on_behalf?: OnBehalfClient | null;
	/** Studio only: who recorded it ("Studio" without `people.view_artist_names`). */
	recorded_by?: string | null;
}

const EXTRA_DECLINED = 'Extra round not accepted: ';

/**
 * "Round 2, sent by Asha Rao, Thu 4 Dec (2 days late, studio only), 9 comments, 1 item approved, counted";
 * a recorded round reads "added by the studio, agreed on a call, 2 Dec" for the client and
 * "added by Lena, …" for the studio.
 */
export function roundHistoryLine(row: RoundLineRow, audience: 'client' | 'studio'): string {
	const parts = [`Round ${row.number}`];
	if (row.sent_by.side === 'client') {
		parts.push(`sent by ${row.sent_by.name}`);
	} else if (audience === 'client') {
		parts.push('added by the studio');
	} else {
		parts.push(`added by ${row.recorded_by || 'the studio'}`);
	}
	if (row.on_behalf) {
		parts.push(agreedLine(row.on_behalf));
	} else {
		let day = shortDay(row.arrived_on);
		// P-6: how late the client was is the studio's information.
		if (audience === 'studio' && row.feedback_due_on) {
			const late = Math.round((utc(row.arrived_on).getTime() - utc(row.feedback_due_on).getTime()) / 86_400_000);
			if (late > 0) day += ` (${late} ${late === 1 ? 'day' : 'days'} late)`;
		}
		parts.push(day);
	}
	parts.push(`${row.comment_count} ${row.comment_count === 1 ? 'comment' : 'comments'}`);
	if (row.approved_count > 0)
		parts.push(`${row.approved_count} ${row.approved_count === 1 ? 'item' : 'items'} approved`);
	parts.push(countLine(row, audience));
	return parts.join(', ');
}

function countLine(row: RoundLineRow, audience: 'client' | 'studio'): string {
	if (row.extra && row.extra_status === 'pending')
		return audience === 'client' ? "extra round, waiting for the studio's OK" : 'extra round, waiting for a Lead Artist';
	if (row.extra && row.extra_status === 'declined') {
		const reason = row.not_counted_reason ?? '';
		const note = reason.startsWith(EXTRA_DECLINED) ? reason.slice(EXTRA_DECLINED.length) : reason;
		return `extra round not accepted: ${note}`;
	}
	if (!row.counted) return "not counted (studio's call)";
	return row.extra ? 'extra round, counted' : 'counted';
}

/** A project's round counts as the API gives them (0125: shared, or per step). */
export interface RoundCounts {
	rounds_used: number;
	round_limit: number;
	extra_rounds: number;
	round_mode?: 'project' | 'milestone' | string;
	step_rounds?: { milestone_id: string; rounds_used: number; extra_rounds: number }[];
}

/** Each step with a round, by name: the included rounds used and the extra ones. */
export function stepCounts(p: RoundCounts, names: Record<string, string>): { id: string; name: string; used: number; extra: number }[] {
	return (p.step_rounds ?? [])
		.filter((s) => names[s.milestone_id])
		.map((s) => ({
			id: s.milestone_id,
			name: names[s.milestone_id],
			used: Math.min(p.round_limit, Math.max(0, s.rounds_used - s.extra_rounds)),
			extra: s.extra_rounds
		}));
}

/**
 * "Rounds used 1 of 3", "Rounds used 3 of 3 + 1 extra". `rounds_used` counts approved extra
 * rounds as well, so the included rounds used are `rounds_used - extra_rounds` (P-7).
 */
export function roundsUsedLine(p: RoundCounts, names: Record<string, string> = {}): string {
	if (p.round_mode === 'milestone') {
		const steps = stepCounts(p, names);
		const head = p.round_limit === 0 ? 'Review rounds: every one needs the studio\'s OK' : `Review rounds: ${p.round_limit} on each review milestone`;
		return steps.length === 0 ? head : `${head} (${steps.map((s) => `${s.name} ${s.used} of ${p.round_limit}${s.extra > 0 ? ` + ${s.extra} extra` : ''}`).join(', ')})`;
	}
	const included = Math.max(0, p.rounds_used - p.extra_rounds);
	if (p.round_limit === 0) return `Rounds used ${included}, every feedback round needs the studio's OK`;
	return `Rounds used ${included} of ${p.round_limit}${p.extra_rounds > 0 ? ` + ${p.extra_rounds} extra` : ''}`;
}
