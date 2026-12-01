/**
 * The review of each milestone as one sentence per audience (Plan 4 Slice D), and the client's
 * "Your action" items it brings. The studio reads how late the client is; the client reads only
 * when feedback was due, never a lateness penalty (D21). A recorded approval says who recorded
 * it to the studio and "on your behalf" to the client, never a studio name (D41).
 */
import type { components } from '$lib/api/schema';
import { istToday } from '$lib/format';
import { dayText, viaPhrase } from './history';
import { dueLine } from '$lib/review/vocabulary';

type S = components['schemas'];
export type ReviewStudio = S['MilestoneReviewStudio'];
export type ReviewClient = S['MilestoneReviewClient'];
export type ReviewStateStudio = S['ReviewStateStudio'];
export type ReviewStateClient = S['ReviewStateClient'];
export type ClientPowers = S['ClientPowers'];

const WEEKDAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

/** A calendar day (`YYYY-MM-DD`) as "Tue 2 Dec", with no time zone involved. */
export function shortDay(day: string): string {
	const [y, m, d] = day.split('-').map(Number);
	if (!y || !m || !d) return day;
	const wd = new Date(Date.UTC(y, m - 1, d)).getUTCDay();
	return `${WEEKDAYS[wd]} ${d} ${MONTHS[m - 1]}`;
}

export interface ReviewLine {
	text: string;
	detail?: string;
	/** `warn` for a late client or an extra round waiting; `good` once approved. */
	tone: 'neutral' | 'warn' | 'good';
}

function line(text: string, tone: ReviewLine['tone'], detail?: string): ReviewLine {
	return detail ? { text, detail, tone } : { text, tone };
}

function quoted(text: string | null | undefined): string | undefined {
	const t = text?.trim();
	return t ? `“${t}”` : undefined;
}

export function reviewLine(m: ReviewStudio, audience: 'studio', today: string): ReviewLine;
export function reviewLine(m: ReviewClient, audience: 'client', today: string): ReviewLine;
export function reviewLine(m: ReviewStudio | ReviewClient, audience: 'studio' | 'client', today: string): ReviewLine;
export function reviewLine(m: ReviewStudio | ReviewClient, audience: 'studio' | 'client', today: string): ReviewLine {
	const version = m.client_number ? `Version ${m.client_number}` : 'The version';
	switch (m.state) {
		case 'with_client': {
			// Gate P-8 / C-6: a reopened review is the client's again until it is approved again.
			if (m.reopened) {
				const on = m.reopened_at ? ` ${dayText(istToday(new Date(m.reopened_at)), today)}` : '';
				return audience === 'studio'
					? line(`Reopened${on} · with the client again`, 'neutral', quoted(m.reopen_reason))
					: line(`Reopened by the studio${on} · you can comment again`, 'neutral', quoted(m.reopen_reason));
			}
			if (audience === 'studio') {
				const s = m as ReviewStudio;
				const since = s.with_client_since ? `With client since ${shortDay(s.with_client_since)}` : 'With client';
				const days = s.client_overdue_days ?? 0;
				if (days > 0) return line(`${since} · Client · ${days} ${days === 1 ? 'day' : 'days'} overdue`, 'warn');
				return line(s.feedback_due_on ? `${since} · feedback due ${shortDay(s.feedback_due_on)}` : since, 'neutral');
			}
			const due = m.feedback_due_on;
			if (!due) return line(`${version} is waiting on you`, 'neutral');
			const verb = due < today ? 'feedback was due' : 'feedback due';
			return line(`${version} is waiting on you · ${verb} ${shortDay(due)}`, 'neutral');
		}
		case 'with_studio': {
			const round = m.last_round ? ` (round ${m.last_round})` : '';
			return line(
				audience === 'studio' ? `Changes requested${round}` : `Your feedback is with the studio${round}`,
				'neutral'
			);
		}
		case 'extra_pending':
			return audience === 'studio'
				? line('Extra round waiting for a Lead', 'warn')
				: line('Waiting for the studio to accept your extra round', 'neutral');
		case 'approved': {
			const on = m.approved_on ? dayText(m.approved_on, today) : '';
			const ob = m.approved_on_behalf;
			if (!ob) return line(on ? `Approved ${on}` : 'Approved', 'good');
			const agreed = `agreed ${viaPhrase(ob.via)}, ${dayText(ob.agreed_on, today)}`;
			if (audience === 'studio') {
				const by = (ob as S['OnBehalfStudio']).recorded_by?.name ?? 'Studio';
				return line(`Approved for the client by ${by} · ${agreed}`, 'good', quoted(ob.note));
			}
			return line(`Approved by the studio on your behalf · ${agreed}`, 'good', quoted(ob.note));
		}
		default:
			return line('Nothing shared for review yet', 'neutral');
	}
}

export interface ActionItem {
	key: string;
	text: string;
	href?: string;
	action?: string;
}

/** The client's "Your action" items from the reviews: what to review and drafts to send. */
export function clientActions(
	projectId: string,
	reviews: ReviewClient[],
	powers: ClientPowers,
	today: string
): ActionItem[] {
	const out: ActionItem[] = [];
	for (const m of reviews) {
		if (m.state === 'with_client' && m.current_version) {
			const due = m.feedback_due_on
				? ` · ${m.feedback_due_on < today ? 'feedback was due' : 'feedback due'} ${shortDay(m.feedback_due_on)}`
				: '';
			out.push({
				key: `review-${m.milestone_id}`,
				text: `Review Version ${m.client_number ?? ''} of ${m.milestone_name}${due}`.replace('Version  of', 'the version of'),
				href: `/projects/${projectId}/versions/${m.current_version}`,
				action: 'Open the review'
			});
		}
		if (powers.send && m.drafts > 0 && m.state !== 'approved') {
			// P-12: the reminder opens the version where the drafts are. (A pending extra round is the
			// studio's move, not the client's action: the review line says so, P-5.)
			out.push({
				key: `drafts-${m.milestone_id}`,
				text: `Your team has ${m.drafts} draft ${m.drafts === 1 ? 'comment' : 'comments'} waiting to be sent`,
				...(m.current_version
					? { href: `/projects/${projectId}/versions/${m.current_version}`, action: 'Open the drafts' }
					: {})
			});
		}
	}
	return out;
}

function daysBetween(from: string, to: string): number {
	const [a, b] = [from, to].map((d) => {
		const [y, m, dd] = d.split('-').map(Number);
		return Date.UTC(y, m - 1, dd);
	});
	return Math.round((b - a) / 86_400_000);
}

/** The Projects home "whose turn" cell: "Client · due in 2 days", "Client · 2 days overdue" (studio), "Studio". */
export function turnText(
	p: { turn: string; turn_due_on?: string | null; client_overdue_days?: number | null },
	today: string
): string {
	if (p.turn !== 'client') return 'Studio';
	const late = p.client_overdue_days ?? 0;
	if (late > 0) return `Client · ${late} ${late === 1 ? 'day' : 'days'} overdue`;
	if (!p.turn_due_on) return 'Client';
	const left = daysBetween(today, p.turn_due_on);
	if (left <= 0) return 'Client · due today';
	return left === 1 ? 'Client · due tomorrow' : `Client · due in ${left} days`;
}

/**
 * The Projects home "Rounds" cell: "1/3", "3/3 (+1 extra)". `rounds_used` counts the approved
 * extra rounds too, so the included rounds used are `rounds_used - extra_rounds` (P-7).
 */
export function roundsText(p: { rounds_used: number; round_limit: number; extra_rounds: number }): string {
	return `${Math.max(0, p.rounds_used - p.extra_rounds)}/${p.round_limit}${p.extra_rounds > 0 ? ` (+${p.extra_rounds} extra)` : ''}`;
}

/**
 * P-10: the review page's feedback due line ("Feedback due Tue 8 Dec", "Feedback was due …") for
 * both audiences. Only while the version waits on the client, and only for the milestone's
 * current version; '' otherwise.
 */
export function versionDueLine(
	milestones: { current_version?: string | null; state: string; feedback_due_on?: string | null }[],
	versionId: string,
	today: string
): string {
	const m = milestones.find((x) => x.current_version === versionId && x.state === 'with_client');
	return m ? dueLine(m.feedback_due_on, today) : '';
}
