/**
 * How the studio's History is laid out: what kind of event each entry is (a small label), the
 * filter that narrows a long list, and the month each entry sits under.
 */
import { rowDay } from '$lib/format';
import type { components } from '$lib/api/schema';

export type HistoryKind = components['schemas']['HistoryKind'];

/** The filters over a long list, in plain words. */
export const HISTORY_FILTERS = [
	{ value: 'all', label: 'Everything' },
	{ value: 'dates', label: 'Dates' },
	{ value: 'approvals', label: 'Approvals' },
	{ value: 'comments', label: 'Comments and rounds' },
	{ value: 'delivery', label: 'Delivery' }
] as const;
export type HistoryFilter = (typeof HISTORY_FILTERS)[number]['value'];

const GROUP: Record<HistoryKind, Exclude<HistoryFilter, 'all'>> = {
	plan_confirmed: 'dates',
	date_change_approved: 'dates',
	date_change_declined: 'dates',
	version_approved: 'approvals',
	items_approved: 'approvals',
	changes_checked: 'approvals',
	feedback_sent: 'comments',
	extra_round_requested: 'comments',
	extra_round_decided: 'comments',
	review_reopened: 'comments',
	finals_released: 'delivery',
	finals_withdrawn: 'delivery',
	dates_shifted: 'dates',
	project_paused: 'dates',
	project_resumed: 'dates'
};

/** The small label on an entry: what kind of event it is. */
export const KIND_WORDS: Record<HistoryKind, string> = {
	plan_confirmed: 'Plan confirmed',
	date_change_approved: 'Date moved',
	date_change_declined: 'Date move declined',
	version_approved: 'Approved',
	items_approved: 'Items approved',
	changes_checked: 'Changes checked',
	feedback_sent: 'Feedback sent',
	extra_round_requested: 'Extra round asked for',
	extra_round_decided: 'Extra round answered',
	review_reopened: 'Review reopened',
	finals_released: 'Delivered',
	finals_withdrawn: 'Taken back',
	dates_shifted: 'Dates moved',
	project_paused: 'On hold',
	project_resumed: 'Back on'
};

/** Whether an entry of this kind shows under the filter. */
export function inFilter(kind: HistoryKind | undefined, filter: HistoryFilter): boolean {
	return filter === 'all' || (!!kind && GROUP[kind] === filter);
}

/** "December 2026": the heading over a month's entries. */
export function monthHeading(day: string): string {
	const [y, m] = day.split('-').map(Number);
	if (!y || !m) return day;
	return new Date(Date.UTC(y, m - 1, 1)).toLocaleString('en-GB', { month: 'long', year: 'numeric', timeZone: 'UTC' });
}

/** "Sat 12 Dec" (with the year when it is not this year). */
export const entryDay = (day: string, today?: string): string => rowDay(day, today);
