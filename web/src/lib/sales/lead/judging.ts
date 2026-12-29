/** The Numbers report for judging each rep (plan of 29 Dec 2026): the periods, the "3 of 4" rule,
 *  the changes from the period before and the columns. Pure, so it is tested without a page. */
import type { components } from '$lib/api/schema';
import { presetRange, shortDay } from './numbers';

export type NumbersReport = components['schemas']['NumbersReport'];
export type ExactReport = components['schemas']['ExactReport'];
export type OldReport = components['schemas']['OldReport'];
export type OldCounts = components['schemas']['OldCounts'];
export type RepLine = components['schemas']['RepLine'];
export type RepMetrics = components['schemas']['RepMetrics'];
export type CountRatio = components['schemas']['CountRatio'];
export type CountPerDay = components['schemas']['CountPerDay'];

// ---- Periods ----

/** The first month the month picker goes back to. */
export const FIRST_MONTH = '2026-02';

const MONTH_NAMES = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];

/** "November 2026" from "2026-11". */
export function monthLabel(month: string): string {
	const [y, m] = month.split('-').map(Number);
	return `${MONTH_NAMES[m - 1]} ${y}`;
}

/** The months to pick from, newest first: this month back to February 2026. */
export function months(today: string): string[] {
	const out: string[] = [];
	let [y, m] = today.slice(0, 7).split('-').map(Number);
	while (`${y}-${String(m).padStart(2, '0')}` >= FIRST_MONTH) {
		out.push(`${y}-${String(m).padStart(2, '0')}`);
		m -= 1;
		if (m === 0) [y, m] = [y - 1, 12];
	}
	return out;
}

/** The last day of "2026-11". */
function monthEnd(month: string): string {
	const [y, m] = month.split('-').map(Number);
	return new Date(Date.UTC(y, m, 0)).toISOString().slice(0, 10);
}

const NAMED = [
	{ value: 'today', label: 'Today' },
	{ value: 'week', label: 'This week' },
	{ value: 'last-week', label: 'Last week' },
	{ value: 'month', label: 'This month' },
	{ value: 'last-month', label: 'Last month' }
] as const;

/** The days of a period ("week", "last-month", "2026-09"...), for `today` (IST). Null for "custom". */
export function periodRange(key: string, today: string): { from: string; to: string } | null {
	switch (key) {
		case 'today':
			return presetRange('Today', today);
		case 'week':
			return presetRange('This week', today);
		case 'last-week':
			return presetRange('Last week', today);
		case 'month':
			return presetRange('This month', today);
		case 'last-month': {
			const last = months(today)[1];
			return last ? { from: `${last}-01`, to: monthEnd(last) } : null;
		}
		default: {
			if (!/^\d{4}-\d{2}$/.test(key)) return null;
			const end = monthEnd(key);
			return { from: `${key}-01`, to: end < today ? end : today };
		}
	}
}

/** The period picker's choices. */
export function periodOptions(today: string): { value: string; label: string }[] {
	// This month and last month are named above; the rest of the months follow.
	const older = months(today).slice(2);
	return [...NAMED, ...older.map((m) => ({ value: m, label: monthLabel(m) })), { value: 'custom', label: 'Custom' }];
}

/** Which choice these days are; "custom" when none. */
export function periodOf(from: string, to: string, today: string): string {
	const hit = periodOptions(today).find((o) => {
		const r = periodRange(o.value, today);
		return r?.from === from && r.to === to;
	});
	return hit?.value ?? 'custom';
}

// ---- Rates: "3 of 4" under 20 ----

/** Below this many in the denominator a percentage says more than the numbers do: show counts. */
export const SMALL = 20;

const percent = (r: CountRatio) => Math.round((r.num / r.den) * 100);

/** What a rate shows: "3 of 4" under 20, else "75%" with "30 of 40" under it; "–" of nothing. */
export function rateParts(r: CountRatio): { main: string; sub: string } {
	if (r.den === 0) return { main: '–', sub: '' };
	if (r.den < SMALL) return { main: `${r.num} of ${r.den}`, sub: '' };
	return { main: `${percent(r)}%`, sub: `${r.num} of ${r.den}` };
}

const one = (x: number) => (Math.round(x * 10) / 10).toString();

/** "12.5" with "250 in 20 days"; "–" when no working day. */
export function perDayParts(p: CountPerDay, target?: number | null): { main: string; sub: string } {
	const sub = `${p.count} in ${p.days} ${p.days === 1 ? 'day' : 'days'}`;
	if (p.days === 0) return { main: '–', sub: p.count ? `${p.count}, no working day` : '' };
	const per = one(p.count / p.days);
	return { main: target == null ? per : `${per} / ${target}`, sub };
}

// ---- Change from the period before ----

/** "+3 (was 5)", "Same as before". */
export function countChange(now: number, before: number): string {
	const d = now - before;
	return d === 0 ? 'Same as before' : `${d > 0 ? '+' : ''}${d} (was ${before})`;
}

/** "+5 points (was 70%)" when both have 20 or more, else "Was 3 of 4". */
export function rateChange(now: CountRatio, before: CountRatio): string {
	if (before.den === 0) return 'Nothing to compare with';
	const was = rateParts(before).main;
	if (now.den < SMALL || before.den < SMALL) return `Was ${was}`;
	const d = percent(now) - percent(before);
	return d === 0 ? 'Same as before' : `${d > 0 ? '+' : ''}${d} ${Math.abs(d) === 1 ? 'point' : 'points'} (was ${was})`;
}

export type Tile = { key: string; label: string; help: string; value: string; sub: string; change: string };

/** The team's (or the rep's own) totals, each with its change from the period before. `listed` is
 *  false when nobody had work: the server then has no one to count overdue next actions of. */
export function tiles(now: RepMetrics, before: RepMetrics | null, listed = true): Tile[] {
	const count = (key: string, label: string, help: string, pick: (m: RepMetrics) => number): Tile => ({
		key,
		label,
		help,
		value: String(pick(now)),
		sub: '',
		change: before ? countChange(pick(now), pick(before)) : ''
	});
	const show = rateParts(now.show_rate);
	return [
		count('calls', 'Calls', 'Every call logged, answered or not', (m) => m.calls_per_day.count),
		count('conversations', 'Conversations', 'Calls somebody answered', (m) => m.conversations_per_day.count),
		count('booked', 'Meetings booked', 'Leads moved to Meeting scheduled', (m) => m.meetings_booked),
		count('held', 'Meetings held', 'Booked leads that reached DC', (m) => m.meetings_held),
		{
			key: 'show-rate',
			label: 'Show rate',
			help: 'Meetings held, out of the booked ones whose date has passed',
			value: show.main,
			sub: show.sub,
			change: before ? rateChange(now.show_rate, before.show_rate) : ''
		},
		{
			key: 'overdue',
			label: 'Overdue now',
			help: 'Next actions past their date today',
			value: listed && now.overdue_now != null ? String(now.overdue_now) : '–',
			sub: '',
			// The server keeps no count of what was overdue before.
			change: ''
		}
	];
}

// ---- The table by rep ----

export type Column = { key: string; label: string; help: string; cell: (m: RepMetrics) => { main: string; sub: string } };
export type Group = { label: string; columns: Column[] };

const plain = (n: number | null | undefined) => ({ main: n == null ? '–' : String(n), sub: '' });

export const GROUPS: Group[] = [
	{
		label: 'Results',
		columns: [
			{ key: 'booked', label: 'Meetings booked', help: 'Leads moved to Meeting scheduled', cell: (m) => plain(m.meetings_booked) },
			{ key: 'held', label: 'Meetings held', help: 'Booked leads that reached DC', cell: (m) => plain(m.meetings_held) },
			{ key: 'show-rate', label: 'Show rate', help: 'Held, out of the booked meetings whose date has passed', cell: (m) => rateParts(m.show_rate) }
		]
	},
	{
		label: 'Skill',
		columns: [
			{ key: 'conversion', label: 'Conversations to meetings', help: 'Leads booked, out of leads with an answered call', cell: (m) => rateParts(m.conversation_to_meeting) }
		]
	},
	{
		label: 'Effort',
		columns: [
			{ key: 'conversations-day', label: 'Conversations a day', help: 'Answered calls for each working day', cell: (m) => perDayParts(m.conversations_per_day) },
			{ key: 'calls-day', label: 'Calls a day (target)', help: 'Calls for each working day, against the target', cell: (m) => perDayParts(m.calls_per_day, m.calls_target) }
		]
	},
	{
		label: 'Discipline',
		columns: [
			{ key: 'follow-ups', label: 'Follow-ups on time', help: 'Next actions done by their date', cell: (m) => rateParts(m.follow_ups_on_time) },
			{ key: 'new-leads', label: 'New leads called in 2 days', help: 'New leads called within 2 working days of being given', cell: (m) => rateParts(m.new_leads_called) },
			{ key: 'overdue', label: 'Overdue now', help: 'Next actions past their date today', cell: (m) => plain(m.overdue_now) }
		]
	}
];

/** Shown beside, outside the groups: it mostly measures the list, so nobody is ranked on it. */
export const PICKUP: Column = { key: 'pickup', label: 'Pick-up rate (context)', help: 'Answered calls out of all calls. It mostly reflects the list, so it does not judge a rep', cell: (m) => rateParts(m.pickup_rate) };

// ---- The weekly trend ----

export const TRENDS: { value: string; label: string; of: (m: RepMetrics) => number | null }[] = [
	{ value: 'booked', label: 'Meetings booked', of: (m) => m.meetings_booked },
	{ value: 'held', label: 'Meetings held', of: (m) => m.meetings_held },
	{ value: 'conversations-day', label: 'Conversations a day', of: (m) => m.conversations_per_day.per_day ?? null },
	{ value: 'calls-day', label: 'Calls a day', of: (m) => m.calls_per_day.per_day ?? null }
];

export type Series = { id: string; name: string; values: (number | null)[] };

/** One line per rep listed in the period, one value per week. */
export function trendSeries(exact: ExactReport, metric: string): Series[] {
	const of = (TRENDS.find((t) => t.value === metric) ?? TRENDS[0]).of;
	return exact.reps.map((r) => ({
		id: r.rep_id,
		name: r.name,
		values: exact.weeks.map((w) => {
			const line = w.reps.find((x) => x.rep_id === r.rep_id);
			return line ? of(line.metrics) : null;
		})
	}));
}

/** A round top for the chart's axis: 4, 10, 20, 50, 100... */
export function niceMax(max: number): number {
	if (max <= 4) return 4;
	const unit = 10 ** Math.floor(Math.log10(max));
	return [1, 2, 5, 10].map((k) => k * unit).find((v) => v >= max) ?? max;
}

// ---- Before 14 Dec ----

export const OLD_COLUMNS: { key: keyof OldCounts; label: string; help: string }[] = [
	{ key: 'leads_worked', label: 'Leads worked', help: 'Leads last called, or last noted, in the month' },
	{ key: 'reached_meeting', label: 'Reached meeting', help: 'Of those, at Meeting scheduled or past it' },
	{ key: 'reached_dc', label: 'Reached DC (held)', help: 'Of those, at DC or past it' },
	{ key: 'onboarded', label: 'Onboarded', help: 'Of those, the company became a client' },
	{ key: 'dead_ends', label: 'Dead ends', help: 'NR, NNF, NC, FOK' },
	{ key: 'other_closed', label: 'Other closed', help: 'Another closed status' },
	{ key: 'still_open', label: 'Still open', help: 'Still being worked' },
	{ key: 'old_notes', label: 'Old-CRM notes', help: 'Notes written in the old CRM in the month' }
];

/** "November 2026", with the days when only part of the month is asked for. */
export function oldMonthTitle(m: { label: string; from: string; to: string }): string {
	const whole = m.from === `${m.label}-01` && m.to === monthEnd(m.label);
	return whole ? monthLabel(m.label) : `${monthLabel(m.label)} (${m.from === m.to ? shortDay(m.from) : `${shortDay(m.from)} to ${shortDay(m.to)}`})`;
}

// ---- The address ----

/** The query of the report and its CSV. */
export function reportQuery(f: { from: string; to: string; market?: string; repId?: string }): string {
	const q = new URLSearchParams({ from: f.from, to: f.to });
	if (f.market) q.set('market', f.market);
	if (f.repId) q.set('rep_id', f.repId);
	return q.toString();
}

/** The rep dashboard's query (`/numbers/rep`) for the same days, so both are of one period. */
export function repDashboardQuery(from: string, to: string, today: string): { query: URLSearchParams; period: 'today' | 'week' | 'month' | 'custom' } {
	const key = periodOf(from, to, today);
	if (key === 'today' || key === 'week' || key === 'month') return { query: new URLSearchParams({ period: key }), period: key };
	return { query: new URLSearchParams({ from, to }), period: 'custom' };
}
