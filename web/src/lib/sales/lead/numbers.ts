/** The Numbers page: the cuts, the columns and the query. Pure, so it is tested without a page. */
import type { components } from '$lib/api/schema';
import type { ReportSection } from '../market';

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
export function query(f: { from: string; to: string; by: By; repId?: string; market?: string }): string {
	const q = new URLSearchParams({ from: f.from, to: f.to, by: f.by });
	if (f.repId) q.set('rep_id', f.repId);
	if (f.market) q.set('market', f.market);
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

/** Whether My numbers shows the talk time tiles. Portal calling is off (reps use their own
 *  phones), so they would read "–" for ever. Recorded talk time is still shown. */
export function showsTalk(callingOn: boolean | undefined, t: { talk_s: number; timed: number }): boolean {
	return !!callingOn || t.talk_s > 0 || t.timed > 0;
}

/** The number columns, in order: each one's heading and how a row (or the total) shows it. */
export const COLUMNS: { label: string; value: (r: NumbersRow) => string; key?: boolean }[] = [
	{ label: 'Calls', value: (r) => String(r.dials), key: true },
	{ label: 'People called', value: (r) => String(r.people_called) },
	{ label: 'Pick-ups', value: (r) => String(r.pickups), key: true },
	{ label: 'Pick-up rate', value: rate, key: true },
	{ label: 'Talk time', value: (r) => talk(r.talk_minutes) },
	{ label: 'Meetings', value: (r) => String(r.meetings), key: true },
	{ label: 'Discovery calls', value: (r) => String(r.discovery_done) },
	{ label: 'Onboarded', value: (r) => String(r.onboarded) },
	{ label: 'Not going ahead', value: (r) => String(r.not_going_ahead) },
	{ label: 'Emails sent', value: (r) => String(r.emails_sent ?? 0) }
];

/** What each heading means, said on hover (a tooltip) and read by a screen reader. */
export const HELP: Record<string, string> = {
	Calls: 'Every call made, answered or not',
	'People called': 'Different people who were called',
	'Pick-ups': 'Calls somebody answered',
	'Pick-up rate': 'Answered calls out of all calls made',
	'Talk time': 'Time spent on answered calls',
	Meetings: 'Meetings booked',
	'Discovery calls': 'Discovery calls held',
	Onboarded: 'Leads whose company became a client',
	'Not going ahead': 'Leads closed after a meeting; the closed status is the reason',
	'Emails sent': 'Emails sent to leads, meeting reminders aside'
};

/** A row's numbers with their labels: a phone shows the label beside each (the total too). `key`
 *  marks the columns that judge a rep (calls, pick-ups, the rate, meetings): drawn stronger, and the
 *  only ones a phone shows until "Show all numbers". */
export function cells(r: NumbersRow, columns = COLUMNS): { label: string; value: string; key: boolean }[] {
	return columns.map((c) => ({ label: c.label, value: c.value(r), key: !!c.key }));
}

/** The import list cut's extra column. */
export const PER_100 = 'Per 100 people';

/** The columns there are to choose from. Talk time is left out while portal calling is off and no
 *  row has any (the rule of My numbers, `showsTalk`). */
export function availableColumns(callingOn: boolean | undefined, rows: Pick<NumbersRow, 'talk_minutes'>[]) {
	const talked = !!callingOn || rows.some((r) => r.talk_minutes > 0);
	return COLUMNS.filter((c) => talked || c.label !== 'Talk time');
}

/** The names of the columns shown until the person chooses: the four that judge a rep. */
export const KEY_COLUMNS: string[] = COLUMNS.filter((c) => c.key).map((c) => c.label);

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

/** The Monday of an ISO week ("2026-W50") as `YYYY-MM-DD`; null when `label` is not one. */
export function isoWeekMonday(label: string): string | null {
	const m = /^(\d{4})-W(\d{2})$/.exec(label);
	if (!m) return null;
	const year = Number(m[1]);
	const week = Number(m[2]);
	// 4 January is always in week 1.
	const jan4 = Date.UTC(year, 0, 4);
	const dow = new Date(jan4).getUTCDay() || 7;
	const monday = jan4 - (dow - 1) * 86_400_000 + (week - 1) * 7 * 86_400_000;
	return new Date(monday).toISOString().slice(0, 10);
}

/** "7 Dec" from `YYYY-MM-DD`. */
export function shortDay(day: string): string {
	const [, m, d] = day.split('-');
	return `${Number(d)} ${MONTHS[Number(m) - 1]}`;
}

/** What a row is called: a week as "Week of 7 Dec" (never "2026-W50"), anything else as the server says. */
export function rowLabel(by: By, row: Pick<NumbersRow, 'label'>): string {
	if (by !== 'week') return row.label;
	const monday = isoWeekMonday(row.label);
	return monday ? `Week of ${shortDay(monday)}` : row.label;
}

/** Where the first week's numbers start when that is after the first day asked for ("The first calls
 *  in these days are in the week of 7 Dec."); empty otherwise. */
export function startsLine(by: By, from: string, rows: Pick<NumbersRow, 'label'>[], firstCallOn?: string | null): string {
	// The server's own first-call day (when it gives one) is exact: "No calls before 7 Dec."
	if (firstCallOn && firstCallOn > from) return `No calls before ${shortDay(firstCallOn)}.`;
	if (by !== 'week' || rows.length === 0) return '';
	const monday = isoWeekMonday(rows[0].label);
	// Only when at least one whole week before the first row is empty: a range that starts a few
	// days before that Monday is simply the same week.
	if (!monday || Date.parse(`${monday}T00:00:00Z`) - Date.parse(`${from}T00:00:00Z`) < 7 * 86_400_000) return '';
	return `The first calls in these days are in the week of ${shortDay(monday)}.`;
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

/** The quick choices above the days (UX review 7.4). */
export const PRESETS = ['Today', 'This week', 'Last week', 'This month'] as const;
export type Preset = (typeof PRESETS)[number];

const dayOf = (d: Date): string => d.toISOString().slice(0, 10);

/** The days of a quick choice, weeks from Monday, for `today` (`YYYY-MM-DD`). Pure. */
export function presetRange(p: Preset, today: string): { from: string; to: string } {
	const t = new Date(`${today}T00:00:00Z`);
	const monday = new Date(t);
	monday.setUTCDate(t.getUTCDate() - ((t.getUTCDay() + 6) % 7));
	switch (p) {
		case 'Today':
			return { from: today, to: today };
		case 'This week':
			return { from: dayOf(monday), to: today };
		case 'Last week': {
			const start = new Date(monday);
			start.setUTCDate(monday.getUTCDate() - 7);
			const end = new Date(monday);
			end.setUTCDate(monday.getUTCDate() - 1);
			return { from: dayOf(start), to: dayOf(end) };
		}
		case 'This month':
			return { from: `${today.slice(0, 8)}01`, to: today };
	}
}

/** Which quick choice the days are, if any (its chip shows pressed). */
export function presetOf(from: string, to: string, today: string): Preset | null {
	return PRESETS.find((p) => {
		const r = presetRange(p, today);
		return r.from === from && r.to === to;
	}) ?? null;
}

// ---- Markets (22 Dec 2026) ----

export type NumbersSection = components['schemas']['NumbersSection'];

/** The rows under a heading: one group per market section, in the server's order, then any row in
 *  no section. With no sections, one group with no heading. */
export function rowGroups(rows: NumbersRow[], sections: NumbersSection[]): { section: NumbersSection | null; rows: NumbersRow[] }[] {
	if (sections.length === 0) return [{ section: null, rows }];
	// Each section lists its own rows: a rep's numbers on that market's leads (a rep who worked
	// both markets is in both). An older server sends only the keys: the rep's whole row.
	const out: { section: NumbersSection | null; rows: NumbersRow[] }[] = sections.map((section) => {
		if (section.rows?.length) return { section, rows: section.rows };
		const keys = new Set(section.keys);
		return { section, rows: rows.filter((r) => keys.has(r.key)) };
	});
	const listed = new Set(sections.flatMap((s) => s.keys));
	const rest = rows.filter((r) => !listed.has(r.key));
	if (rest.length) out.push({ section: null, rows: rest });
	return out;
}

/** "7 Dec", or "7 Dec to 13 Dec". */
export function daysLabel(from: string, to: string): string {
	return from === to ? shortDay(from) : `${shortDay(from)} to ${shortDay(to)}`;
}

/** The sections of the sales manager's WhatsApp report, on any team view (by rep, week, list,
 *  segment or country), each row named as the table names it ("Week of 7 Dec"). */
export function reportSections(rows: NumbersRow[], sections: NumbersSection[], by?: By): ReportSection[] {
	const named = (r: NumbersRow) => (by ? { ...r, label: rowLabel(by, r) } : r);
	return rowGroups(rows, sections).flatMap((g) => (g.section ? [{ label: g.section.label, rows: g.rows.map(named), totals: g.section.totals }] : []));
}

