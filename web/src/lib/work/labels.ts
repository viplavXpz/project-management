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
