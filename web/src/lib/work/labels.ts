import { daysBetween, formatDay, formatDayWithWeekday } from '$lib/schedule/dates';

/** The group headings, in the order the page shows them (Plan 5 D15). */
export const GROUP_LABEL = {
	overdue: 'Overdue',
	today: 'Today',
	this_week: 'This week',
	later: 'Later'
} as const;
export type GroupKey = keyof typeof GROUP_LABEL;
export const GROUP_KEYS = Object.keys(GROUP_LABEL) as GroupKey[];

export const STATUS_OPTIONS = [
	{ value: 'not_started', label: 'Not started' },
	{ value: 'in_progress', label: 'In progress' },
	{ value: 'done', label: 'Done' }
] as const;
export type WorkStatusValue = (typeof STATUS_OPTIONS)[number]['value'];

/** "started 2 Dec", "starts today" or "starts Mon 8 Dec". `today` comes from the API (IST). */
export function startLabel(start: string, today: string): string {
	if (start < today) return `started ${formatDay(start)}`;
	if (start === today) return 'starts today';
	return `starts ${formatDayWithWeekday(start)}`;
}

/** "2 days overdue", "due today" or "5 working days left". */
export function dueLabel(end: string, today: string, workingDaysLeft: number): string {
	if (end < today) {
		const n = daysBetween(end, today);
		return `${n} ${n === 1 ? 'day' : 'days'} overdue`;
	}
	if (end === today) return 'due today';
	if (workingDaysLeft === 0) return 'no working days left';
	return `${workingDaysLeft} working ${workingDaysLeft === 1 ? 'day' : 'days'} left`;
}

/** "◆ client date 12 Dec": the date the client agreed (Plan 5 wording: never "agreed_date"). */
export function clientDateLabel(agreed: string): string {
	return `◆ client date ${formatDay(agreed)}`;
}

/** What a status button needs of a work item: whether Done may be chosen and, if not, why. */
export interface DoneRule {
	can_set_done: boolean;
	milestone: { kind: 'review' | 'internal' | 'delivery' };
}

/**
 * The short reason Done is not offered (gate S-1): a review task is done when the client
 * approves, a delivery task when the files are released. Null when Done may be chosen.
 */
export function doneHint(item: DoneRule): string | null {
	if (item.can_set_done) return null;
	return item.milestone.kind === 'delivery' ? 'Done when the files are released' : 'Done when the client approves';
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
