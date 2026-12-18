import { checkerWord } from '$lib/review/qc-rules';
import { daysBetween, formatDay, formatDayWithWeekday } from '$lib/schedule/dates';

/**
 * The group headings, in the order the page shows them: what the person must do about it.
 * Late (past its end), Today (it should be under way: its start has come), Coming up (not yet).
 * The server's four groups (Overdue, Today, This week, Later) are regrouped here by `groupOf`.
 */
export const GROUP_LABEL = {
	late: 'Late',
	today: 'Today',
	coming: 'Coming up'
} as const;
export type GroupKey = keyof typeof GROUP_LABEL;
export const GROUP_KEYS = Object.keys(GROUP_LABEL) as GroupKey[];

/**
 * Which of the three groups an item sits in. Late is the server's Overdue. Work whose start has
 * come (started or not) is Today, so untouched work is never filed under "later"; the row then says
 * it should have started. Dates not set yet, and work now with the client, wait under Coming up.
 */
export function groupOf(
	server: string,
	item: { start: string; is_placeholder: boolean; with_client_since?: string | null; on_hold?: boolean },
	today: string
): GroupKey {
	if (server === 'overdue') return 'late';
	if (server === 'today') return 'today';
	if (item.is_placeholder || item.with_client_since || item.on_hold) return 'coming';
	return item.start <= today ? 'today' : 'coming';
}

/** "Should have started Mon 7 Dec": untouched work whose planned first day is past (null otherwise). */
export function lateStartLabel(item: { start: string; end: string }, status: string, today: string): string | null {
	if (status !== 'not_started' || item.start >= today || item.end < today) return null;
	return `Should have started ${formatDayWithWeekday(item.start)}`;
}

/** How urgent the time left is: late (red), soon (amber, 2 working days or fewer), else plain. */
export function urgency(end: string, today: string, workingDaysLeft: number): 'late' | 'soon' | 'plain' {
	if (end < today) return 'late';
	return workingDaysLeft <= 2 ? 'soon' : 'plain';
}

/** For a job that starts later: "Starts Fri 25 Dec, 7 working days" (one statement, not two). */
export function laterStartLine(start: string, today: string, workingDays: number): string | null {
	if (start <= today) return null;
	return `Starts ${formatDayWithWeekday(start)}, ${workingDays} working ${workingDays === 1 ? 'day' : 'days'}`;
}

/** A job that runs past a freelancer's last day: the sentence under it (null when it does not). */
export function pastAccessLine(end: string, accessEndsOn: string | null | undefined, done: boolean): string | null {
	if (!accessEndsOn || done || end <= accessEndsOn) return null;
	return `Ends after your access (${formatDayWithWeekday(accessEndsOn)}). Ask the studio.`;
}

/** The banner for a freelancer whose access ends within a week: null otherwise. */
export function accessBanner(accessEndsOn: string | null | undefined, today: string): string | null {
	if (!accessEndsOn || accessEndsOn < today) return null;
	const n = daysBetween(today, accessEndsOn);
	if (n > 7) return null;
	const when = n === 0 ? 'today' : n === 1 ? 'tomorrow' : `in ${n} days`;
	return `Your access ends ${when}, on ${formatDayWithWeekday(accessEndsOn)}. Hand over or finish what you can.`;
}

/** Why a status cannot be set here (null when it can): what finishes this kind of job. */
export function whyNotSettable(kind: 'review' | 'internal' | 'delivery'): string | null {
	if (kind === 'delivery') return 'Set when the final files are delivered';
	if (kind === 'review') return 'Set by the client\'s approval';
	return null;
}

export const STATUS_OPTIONS = [
	{ value: 'not_started', label: 'Not started' },
	{ value: 'in_progress', label: 'In progress' },
	{ value: 'done', label: 'Done' }
] as const;
export type WorkStatusValue = (typeof STATUS_OPTIONS)[number]['value'];

/** "starts today" or "starts Mon 8 Dec"; nothing once the planned day is past. `today` comes from the API (IST). */
export function startLabel(start: string, today: string): string {
	// The planned first day is in the row's dates; nobody said the work began then.
	if (start < today) return '';
	if (start === today) return 'starts today';
	return `starts ${formatDayWithWeekday(start)}`;
}

/** "2 days late", "due today" or "5 working days left". */
export function dueLabel(end: string, today: string, workingDaysLeft: number): string {
	if (end < today) {
		const n = daysBetween(end, today);
		return `${n} ${n === 1 ? 'day' : 'days'} late`;
	}
	if (end === today) return 'due today';
	if (workingDaysLeft === 0) return 'no working days left';
	return `${workingDaysLeft} working ${workingDaysLeft === 1 ? 'day' : 'days'} left`;
}

/** "client date 12 Dec": the date the client agreed (Plan 5 wording: never "agreed_date"). */
export function clientDateLabel(agreed: string): string {
	return `client date ${formatDay(agreed)}`;
}

/** What a status button needs of a work item: whether Done may be chosen and, if not, why. */
export interface DoneRule {
	can_set_done: boolean;
	milestone: { kind: 'review' | 'internal' | 'delivery' };
}

/**
 * The short reason Done is not offered (gate S-1): a review task is done when the client
 * approves, a delivery task when the files are delivered. Null when Done may be chosen.
 */
export function doneHint(item: DoneRule): string | null {
	if (item.can_set_done) return null;
	return item.milestone.kind === 'delivery' ? 'Done when the files are delivered' : 'Done when the client approves';
}

/** The dates line: "Dates not set yet" for a template's placeholder dates (gate C-6), else null. */
export function placeholderLabel(item: { is_placeholder: boolean }): string | null {
	return item.is_placeholder ? 'Dates not set yet' : null;
}

const FIX_VIA: Record<string, string> = {
	call: "the client's call",
	meeting: "the client's meeting",
	email: "the client's email",
	whatsapp: "the client's WhatsApp message"
};

/** Where a fix came from (Plan 5 D17): "From the client's call, 2 Dec" when the studio logged it, never a name. */
export function fixSourceLabel(recorded: { via: string; agreed_on: string } | undefined | null): string {
	if (!recorded) return "From the client's review";
	const via = FIX_VIA[recorded.via];
	return via ? `From ${via}, ${formatDay(recorded.agreed_on)}` : `From the client, ${formatDay(recorded.agreed_on)}`;
}

/** "Fix #4, frame 121" / "Fix #5, 3D pin" (frames count from 1 on screen, from 0 in the API). */
export function fixPlaceLabel(f: { number?: number | null; frame?: number | null; is_pin: boolean }): string {
	const head = f.number != null ? `Fix #${f.number}` : 'Fix';
	if (f.is_pin) return `${head}, 3D pin`;
	if (f.frame != null) return `${head}, frame ${f.frame + 1}`;
	return head;
}

/** The strip on a client fix. Done is the S1 mark: "Done, waiting for the next version". */
export const FIX_OPTIONS = [
	{ value: 'not_started', label: 'Not started' },
	{ value: 'in_progress', label: 'In progress' },
	{ value: 'done', label: 'Done' }
] as const;
export type FixState = (typeof FIX_OPTIONS)[number]['value'];

/** Where a fix stands for its artist: the Done mark wins, then "started", else not started. */
export function fixState(f: { done: boolean; status: string }): FixState {
	if (f.done) return 'done';
	return f.status === 'in_progress' ? 'in_progress' : 'not_started';
}

/** "In Draft 2, with Lena": the files for this fix are in a draft the client does not have yet. */
export function inDraftLabel(d: { number: number; with?: string | null }): string {
	return `In Draft ${d.number}, with ${d.with?.trim().split(/\s+/)[0] || 'the Lead Artist'}`;
}

/** "1 comment from the client to fix" / "10 comments from clients to fix"; none left: what is on its way. */
export function fixesHeading(n: number): string {
	if (n === 0) return 'Comments from clients, nothing left to fix';
	return n === 1 ? '1 comment from the client to fix' : `${n} comments from clients to fix`;
}

/** The version id inside a fix's review link (`/projects/{p}/versions/{v}?...`), or null. */
export function versionOfLink(link: string): string | null {
	const m = /\/versions\/([^/?#]+)/.exec(link);
	return m ? decodeURIComponent(m[1]) : null;
}

/** "Next version due Mon 7 Dec", "On hold", or "Dates not set yet" for template dates. */
export function nextVersionLabel(due: string | null, placeholder: boolean, onHold = false): string {
	if (onHold) return 'On hold';
	if (placeholder || !due) return 'Dates not set yet';
	return `Next version due ${formatDayWithWeekday(due)}`;
}

/** A draft that came back from QC, one line: what the checker said and what is next. */
export function draftLine(d: { state: string; checker: string; may_share: boolean }): string {
	if (d.state === 'needs_work') return `Needs work, says ${checkerWord(d.checker)}`;
	return `QC passed by ${checkerWord(d.checker)}. ${d.may_share ? 'Ready to share with the client.' : 'A colleague shares it.'}`;
}
