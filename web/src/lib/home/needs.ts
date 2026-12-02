/**
 * The words of "Needs you" and "Your action" (Plan 6 D3, D5, D6, D7): one line per item, its
 * button, the drafts note, the sentence for people who cannot finish it, and the heading. The
 * items and who can act on them come from the server (`GET …/progress`); nothing here decides
 * what waits. The client is never told it is late: "feedback was due", never "overdue" (D21).
 */
import { IST_DEADLINE } from '$lib/format';
import { shortDay } from '$lib/project/review-summary';
import type { NeedItem } from './types';

/** The sentence for people who cannot finish an item (D3), the only place it is written. */
export const CANNOT_FINISH: Record<NeedItem['kind'], string> = {
	confirm_plan: 'A client lead confirms this here, or tells the studio, who records it for you.',
	decide_date_change: 'A client lead decides this here, or tells the studio, who records it for you.',
	review: 'A client lead approves or sends the feedback here, or tells the studio, who records it for you.'
};

/** What the item asks, in one line. `today` is the IST day (`YYYY-MM-DD`). */
export function needLine(n: NeedItem, today: string): string {
	const name = n.milestone_name ?? '';
	// SPEC-3: a plan or date change is due two working days after it was sent (the server's one
	// rule); "was due", never "late" (D21).
	const due = n.due_on ? ` · ${n.due_on < today ? 'was due' : 'due'} ${shortDay(n.due_on)}` : '';
	switch (n.kind) {
		case 'confirm_plan':
			return (n.plan_update ? 'Please confirm the updated plan' : 'Please confirm the plan') + due;
		case 'decide_date_change':
			if (n.change_kind === 'remove') return `The studio asks to remove ${name}${due}`;
			if (n.change_kind === 'make_internal') return `The studio asks to make ${name} internal${due}`;
			return (
				(n.from && n.to
					? `The studio asks to move ${name} from ${shortDay(n.from)} to ${shortDay(n.to)}`
					: `The studio asks to move ${name}`) + due
			);
		case 'review': {
			const what = n.client_number
				? `Review Version ${n.client_number} of ${name}`
				: `Review the new version of ${name}`;
			if (!n.due_on) return what;
			return n.due_on < today
				? `${what} · feedback was due ${shortDay(n.due_on)}`
				: `${what} · feedback due ${shortDay(n.due_on)} (${IST_DEADLINE})`;
		}
	}
}

/** The item's button (D5). The decision itself is taken where the link leads. */
export function needButton(n: NeedItem): string {
	switch (n.kind) {
		case 'confirm_plan':
			return 'Confirm plan';
		case 'decide_date_change':
			if (n.blocked_by_plan) return 'Confirm the plan first';
			return n.change_kind === 'move' ? 'Approve date change' : 'Decide on the change';
		case 'review':
			return 'Open the review';
	}
}

/** "Your team has 3 draft comments waiting to be sent" (people who can send; '' when none). */
export function draftsLine(n: NeedItem): string {
	const d = n.drafts ?? 0;
	if (d <= 0) return '';
	return `Your team has ${d} draft ${d === 1 ? 'comment' : 'comments'} waiting to be sent`;
}

/** Said when no active client lead could finish the item (P-2): the studio is the one waiting. */
export const NO_LEAD = 'Waiting for the studio to hear from your team';

/** The D3 sentence when the caller cannot finish the item here; '' when they can. */
export function cannotFinishLine(n: NeedItem): string {
	if (n.can_finish) return '';
	return n.client_lead_present === false ? NO_LEAD : CANNOT_FINISH[n.kind];
}

/** Where an item leads, or null when the person cannot open it (C-2). */
export function needHref(n: NeedItem): string | null {
	if (n.can_open === false || !n.href) return null;
	return n.href;
}

/** "Waiting for your client lead", or the studio sentence when none of these has an active lead (P-2). */
export function waitingHeading(items: readonly NeedItem[]): string {
	return items.length > 0 && items.every((n) => n.client_lead_present === false)
		? NO_LEAD
		: 'Waiting for your client lead';
}

/** Screen-reader context for a bare "Open" link: what it opens. */
export function openContext(n: NeedItem, today: string): string {
	return `${n.project_name}: ${needLine(n, today)}`;
}

/** The project page's heading for "Your action" (D7). */
export function needsHeading(items: readonly NeedItem[]): string {
	if (items.length === 0) return 'Nothing is waiting for you';
	return items.some((n) => n.can_act) ? 'Your action' : waitingHeading(items);
}
