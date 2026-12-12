/** The Numbers page: the cuts, the columns and the query. Pure, so it is tested without a page. */
import type { components } from '$lib/api/schema';

export type NumbersResponse = components['schemas']['NumbersResponse'];
export type NumbersRow = components['schemas']['NumbersRow'];
export type By = components['schemas']['By'];

export const CUTS: { value: By; label: string }[] = [
	{ value: 'week', label: 'Week' },
	{ value: 'rep', label: 'Rep' },
	{ value: 'list', label: 'Import list' },
	{ value: 'segment', label: 'Segment' },
	{ value: 'country', label: 'Country' }
];

/** The word the first column is headed with. */
export function cutLabel(by: By): string {
	return CUTS.find((c) => c.value === by)?.label ?? 'Week';
}

/** "8 weeks", "1 rep": how many rows the table has, over it. */
export function countLine(by: By, n: number): string {
	const word = by === 'list' ? 'import list' : by === 'country' ? 'countr' : cutLabel(by).toLowerCase();
	const many = by === 'country' ? 'countries' : `${word}s`;
	return `${n} ${n === 1 ? (by === 'country' ? 'country' : word) : many}`;
}

/** The table's name over its count: "Weeks", "Reps", "Import lists". */
export function groupName(by: By): string {
	const plural = countLine(by, 2).slice(2);
	return plural.charAt(0).toUpperCase() + plural.slice(1);
}

/** The query string of the page and of its CSV (the same filters). */
export function query(f: { from: string; to: string; by: By; repId?: string }): string {
	const q = new URLSearchParams({ from: f.from, to: f.to, by: f.by });
	if (f.repId) q.set('rep_id', f.repId);
	return q.toString();
}

/** "12%" for a rate between 0 and 1; "–" when nothing was dialled. */
export function rate(r: NumbersRow): string {
	return r.dials === 0 ? '–' : `${Math.round(r.pickup_rate * 100)}%`;
}

/** Talk time as "1 h 05 min" or "42 min". */
export function talk(minutes: number): string {
	if (minutes < 60) return `${minutes} min`;
	return `${Math.floor(minutes / 60)} h ${String(minutes % 60).padStart(2, '0')} min`;
}

/** The number columns, in order: each one's heading and how a row (or the total) shows it. */
export const COLUMNS: { label: string; value: (r: NumbersRow) => string }[] = [
	{ label: 'Dials', value: (r) => String(r.dials) },
	{ label: 'People called', value: (r) => String(r.people_called) },
	{ label: 'Pick-ups', value: (r) => String(r.pickups) },
	{ label: 'Pick-up rate', value: rate },
	{ label: 'Talk time', value: (r) => talk(r.talk_minutes) },
	{ label: 'Meetings', value: (r) => String(r.meetings) },
	{ label: 'Discovery calls', value: (r) => String(r.discovery_done) },
	{ label: 'Onboarded', value: (r) => String(r.onboarded) },
	{ label: 'Not going ahead', value: (r) => String(r.not_going_ahead) }
];

/** What each heading means, said on hover (a tooltip) and read by a screen reader. */
export const HELP: Record<string, string> = {
	Dials: 'Every call made, answered or not',
	'People called': 'Different people who were called',
	'Pick-ups': 'Calls somebody answered',
	'Pick-up rate': 'Answered calls out of people called',
	'Talk time': 'Time spent on answered calls',
	Meetings: 'Meetings booked',
	'Discovery calls': 'Discovery calls held',
	Onboarded: 'Leads whose company became a client',
	'Not going ahead': 'Leads closed for a reason other than onboarding'
};

/** A row's numbers with their labels: a phone shows the label beside each (the total too). */
export function cells(r: NumbersRow): { label: string; value: string }[] {
	return COLUMNS.map((c) => ({ label: c.label, value: c.value(r) }));
}

/** Per 100 people, for a list: "5.0 pick-ups, 1.5 meetings". */
export function per100(r: NumbersRow): string {
	const p = r.per_100_people;
	return p ? `${p.pickups.toFixed(1)} pick-ups, ${p.meetings.toFixed(1)} meetings` : '';
}

/** Whether a range is within what the server takes (400 days). */
export function rangeOk(from: string, to: string): boolean {
	const a = Date.parse(`${from}T00:00:00Z`);
	const b = Date.parse(`${to}T00:00:00Z`);
	if (Number.isNaN(a) || Number.isNaN(b) || b < a) return false;
	return (b - a) / 86_400_000 + 1 <= 400;
}
