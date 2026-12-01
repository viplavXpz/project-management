/**
 * The month line of the timeline's day header, without the browser (Plan 5 QA-3). The visible
 * days are cut into one segment per month, each as wide as its own days; a label is chosen to
 * fit that width, so two months can never print over each other (at the year zoom a month is
 * only about 120 px wide).
 */
import { dayFromNumber, monthLabel } from './dates';

const MONTHS_SHORT = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

/** "December 2026", "Dec 2026", "Dec", or '' for what fits in `width` pixels (0.78rem, bold). */
export function monthText(day: string, width: number): string {
	const m = MONTHS_SHORT[Number(day.slice(5, 7)) - 1];
	if (width >= 130) return monthLabel(day);
	if (width >= 72) return `${m} ${day.slice(0, 4)}`;
	if (width >= 36) return m;
	return '';
}

export interface MonthSegment {
	/** The first visible day of the month, as a date. */
	day: string;
	/** Index of its first visible day (from the canvas start). */
	index: number;
	/** Visible days of the month. */
	days: number;
	text: string;
}

/** One segment per month for the visible days `[first, last]` (indexes from `canvasStartN`). */
export function monthSegments(canvasStartN: number, first: number, last: number, dayWidth: number): MonthSegment[] {
	const out: MonthSegment[] = [];
	for (let i = first; i <= last; i++) {
		const day = dayFromNumber(canvasStartN + i);
		const prev = out[out.length - 1];
		if (!prev || day.endsWith('-01')) out.push({ day, index: i, days: 1, text: '' });
		else prev.days++;
	}
	for (const s of out) s.text = monthText(s.day, s.days * dayWidth);
	return out;
}
