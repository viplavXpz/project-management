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
}

/** "Round 2 of 3"; an extra round; or, with a limit of 0, "Every feedback round needs the studio's OK". */
export function roundLine(next: RoundNextView, audience: 'client' | 'studio' = 'client'): string {
	if (next.limit === 0) return "Every feedback round needs the studio's OK";
	if (next.extra) {
		const used =
			next.limit === 1 ? 'the 1 included round is used' : `all ${next.limit} included rounds are used`;
		return `Extra round: ${used}; the studio accepts it before work starts`;
	}
	// QA-11: the studio reads the client's NEXT round, so "Round 2 of 3" must not look like rounds used.
	return audience === 'studio' ? `Next client round: ${next.number} of ${next.limit}` : `Round ${next.number} of ${next.limit}`;
}

/**
 * The studio's record button: "Record as round 2", "Record as extra round 4" (P-16). With nothing
 * logged the press records only checks or item approvals, not a round (gate P-2): "Record their answer".
 */
export function recordLabel(next: RoundNextView, loggedCount = 1): string {
	if (loggedCount === 0) return 'Record their answer';
	return next.extra ? `Record as extra round ${next.number}` : `Record as round ${next.number}`;
}

/** What the send dialog says before sending (D4: a second send on one version is another round). */
export function sendNotice(next: RoundNextView): string {
	if (next.extra)
		return 'This is an extra round. The studio reads it now, but work starts only when they accept it.';
	return `This starts round ${next.number} of ${next.limit}.`;
}

/** What the record dialog says before recording (D6: a logged round at the limit). */
export function recordNotice(next: RoundNextView): string {
	if (next.extra) return 'This is an extra round: the client asked for it.';
	return `This becomes round ${next.number} of ${next.limit}.`;
}

/** "8 of 9 changes made". */
export function addressedLine(n: number, total: number): string {
	return `${n} of ${total} ${total === 1 ? 'change' : 'changes'} made`;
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
 * "Round 2 · sent by Asha Rao · Thu 4 Dec (2 days late, studio only) · 9 comments · 1 item approved · counted";
 * a recorded round reads "sent by the studio on your behalf · agreed on a call, 2 Dec" for the
 * client and "recorded for the client by Lena · …" for the studio.
 */
export function roundHistoryLine(row: RoundLineRow, audience: 'client' | 'studio'): string {
	const parts = [`Round ${row.number}`];
	if (row.sent_by.side === 'client') {
		parts.push(`sent by ${row.sent_by.name}`);
	} else if (audience === 'client') {
		parts.push('sent by the studio on your behalf');
	} else {
		parts.push(`recorded for the client by ${row.recorded_by || 'Studio'}`);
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
	return parts.join(' · ');
}

function countLine(row: RoundLineRow, audience: 'client' | 'studio'): string {
	if (row.extra && row.extra_status === 'pending')
		return audience === 'client' ? "extra round, waiting for the studio's OK" : 'extra round, waiting for a Lead';
	if (row.extra && row.extra_status === 'declined') {
		const reason = row.not_counted_reason ?? '';
		const note = reason.startsWith(EXTRA_DECLINED) ? reason.slice(EXTRA_DECLINED.length) : reason;
		return `extra round not accepted: ${note}`;
	}
	if (!row.counted) return "not counted (studio's call)";
	return row.extra ? 'extra round, counted' : 'counted';
}

/**
 * "Rounds used 1 of 3", "Rounds used 3 of 3 + 1 extra". `rounds_used` counts approved extra
 * rounds as well, so the included rounds used are `rounds_used - extra_rounds` (P-7).
 */
export function roundsUsedLine(p: { rounds_used: number; round_limit: number; extra_rounds: number }): string {
	const included = Math.max(0, p.rounds_used - p.extra_rounds);
	if (p.round_limit === 0) return `Rounds used ${included} · every feedback round needs the studio's OK`;
	return `Rounds used ${included} of ${p.round_limit}${p.extra_rounds > 0 ? ` + ${p.extra_rounds} extra` : ''}`;
}
