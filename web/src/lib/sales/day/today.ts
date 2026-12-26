/** Words of the Today page (design §7.1). */
import { clock, dayAndClock, rowDay, weekdayName } from '$lib/format';
import { localTime } from '../people/local-time';
import { zonedToday } from '../rep-zone';

/** "18 of 50 called today"; at the target, "50 of 50 called today. Target reached." */
export function headerLine(called: number, target: number): string {
	const line = `${called} of ${target} called today`;
	return called >= target ? `${line}. Target reached.` : line;
}

/** The banner when the sales lead looks at a rep's day: "You are viewing Asha's day". */
export function viewingLine(name: string): string {
	const first = name.trim().split(/\s+/)[0] || name;
	return `You are viewing ${first}'s day`;
}

/** What a row of Today says about its next step and its calling hours. */
export interface RowAction {
	follow_up_on?: string | null;
	follow_up_action?: string | null;
	replied_on?: string | null;
	/** Held back: when the lead may next be called (an instant). Outside the lead's calling hours,
	 *  and a timed call-back until 10 minutes before its time (round 2, 24 Dec). */
	calls_from?: string | null;
	/** A follow-up's time: with today's date, a timed call-back (or timed Email or WhatsApp). */
	follow_up_time?: string | null;
}

/** When a row is looked at: the rep's calendar day (for "is the next action due") and the instant. */
export interface At {
	day: string;
	now: number;
}

/** Now, by the browser's clock (the rep's day when the caller knows it better). */
export function atNow(day?: string, now: number = Date.now()): At {
	return { day: day ?? new Date(now).toISOString().slice(0, 10), now };
}

/** A Today row's main button (CRM feedback, 14 Dec): a reply is answered where it came, a due
 *  Email or WhatsApp next action is written, anything else is a Call. */
export function actionLabel(row: RowAction, day: string): 'Call' | 'Email' | 'WhatsApp' {
	if (row.replied_on === 'whatsapp') return 'WhatsApp';
	if (row.replied_on === 'email') return 'Email';
	const due = !!row.follow_up_on && row.follow_up_on <= day;
	if (due && row.follow_up_action === 'email') return 'Email';
	if (due && row.follow_up_action === 'whatsapp') return 'WhatsApp';
	return 'Call';
}

/** A timed next action of today: its date is today and it has a time (not a reply). */
export function isTimedToday(row: RowAction, day: string): boolean {
	return !row.replied_on && row.follow_up_on === day && !!row.follow_up_time;
}

/** Held back until its `calls_from` passes: a Call outside the lead's calling hours, and a timed
 *  next action of any kind until it comes up (round 3, sdr #9: a timed Email or WhatsApp was
 *  offered from the morning). A reply, and an Email or a WhatsApp with no time, are never held. */
export function isHeld(row: RowAction, at: At): boolean {
	if (!row.calls_from) return false;
	const from = Date.parse(row.calls_from);
	if (!Number.isFinite(from) || from <= at.now) return false;
	return actionLabel(row, at.day) === 'Call' || isTimedToday(row, at.day);
}

/** The first moment a held row wakes up (its `calls_from`), or null when none is held. */
export function nextWake(rows: Iterable<RowAction & { done?: boolean }>, at: At): string | null {
	let first: string | null = null;
	for (const r of rows) {
		if (r.done || !isHeld(r, at)) continue;
		if (first === null || Date.parse(r.calls_from!) < Date.parse(first)) first = r.calls_from!;
	}
	return first;
}

/** When the calls that are held can start, in the rep's clock: "No one else can be called now.
 *  Next calls from 14:30 your time." (`all`: nobody on the list can be called yet, "No one can be
 *  called now."). "09:00 tomorrow" when it is the rep's next day. */
export function heldLine(callsFrom: string, zone: string, now: Date = new Date(), all = false): string {
	const at = new Date(callsFrom);
	const time = localTime(zone, at);
	let tomorrow = false;
	try {
		tomorrow = zonedToday(zone, at) > zonedToday(zone, now);
	} catch {
		tomorrow = false;
	}
	const when = time ? ` Next calls from ${time}${tomorrow ? ' tomorrow' : ''} your time.` : '';
	return `${all ? 'No one can be called now.' : 'No one else can be called now.'}${when}`;
}

type Listed = {
	sections: { total: number; items: ({ person_id: string; worked?: boolean | null } & RowAction)[] }[];
	target: number;
	called_today?: number;
	/** Calls counted today; the server sends it from round 6 (2.2). */
	dials_today?: number;
	/** Of Priority's total, the leads with no next step: listed, not the day's work. */
	no_next_step?: number;
	/** The rep is short of people for the day (the server's count, round 7, 2.4). */
	short?: boolean | null;
};

/** The calls made today, counted against the target (D11): the header's number and meter, the
 *  team board's and My numbers' (round 6, 2.2). The people called, from an older server. */
export function callsMade(today: { dials_today?: number; called_today?: number }): number {
	return today.dials_today ?? today.called_today ?? 0;
}

/** The first person to call ("Start calling"), or null when the day is empty. A row held back
 *  (calling hours, a call-back not yet come up) is skipped, and so is one the server says is
 *  worked for now (round 2, 24 Dec: "Open first lead" opened a lead already called). */
export function firstPerson(today: Listed, at: At = atNow()): string | null {
	for (const s of today.sections) {
		const open = s.items.find((i) => ready(i, at));
		if (open) return open.person_id;
	}
	return null;
}

/** A reason without the "calls from 14:30 your time" a held row ends with, and that part. A timed
 *  call-back (its reason is its time, "16:00") says when it comes up instead: "comes up at 15:50"
 *  (round 3, ux #8: "calls from" read as the lead's calling hours). */
export function splitCalls(reason: string): { rest: string; calls: string } {
	const said = /calls from [^·]*?your time/.exec(reason)?.[0] ?? '';
	const rest = said ? reason.replace(/\s*·?\s*calls from [^·]*?your time/, '').replace(/^\s*·\s*/, '').trim() : reason;
	const calls = said && /^\d{2}:\d{2}$/.test(rest) ? said.replace(/^calls from (.*?) your time$/, 'comes up at $1') : said;
	return { rest, calls };
}

/** Time to ask for fresh leads: the server says so (`short`, round 7, 2.4). It counts people, as
 *  the top-up does (everyone listed and not worked yet, plus the different people worked or
 *  called today), so Today asks exactly when a top-up would give some; the meter counts calls.
 *  An answer without `short` never asks. */
export function isShort(today: { short?: boolean | null; target: number }): boolean {
	return today.short === true;
}

/** "N leads ready": the people listed who can be called now (round 7, 2.6), one rule with "Next
 *  up" and "Open first lead": a row worked for now or held back (calling hours, a call-back not yet
 *  come up) is not ready. Rows beyond the ones listed (a section's `total`) count as ready. */
export function readyCount(today: Listed, at: At = atNow()): number {
	let n = 0;
	for (const s of today.sections) n += s.total - s.items.filter((i) => !ready(i, at)).length;
	return Math.max(0, n);
}

/** A row "Start calling", "Next up" and "N leads ready" count: not done here, not worked for now
 *  (the server's word), not held back. */
export function ready(row: RowAction & { worked?: boolean | null; done?: boolean }, at: At): boolean {
	return !row.done && !row.worked && !isHeld(row, at);
}

// ---- Today as one queue (sales redesign, Part 3) ----

/** The sections' headings, one name with Today's table (review 8.8). The owner's rule B (23 Dec
 *  2026): "Priority" (was "Next actions due") and "New leads" (was "Fresh"); the keys stay. */
export const HEADINGS: Record<string, string> = {
	replied: 'Replied',
	due: 'Priority',
	timed: 'Timed call-backs',
	retry: 'Try again',
	fresh: 'New leads'
};

/** A status as Today shows it beside a lead's name (rule C, 23 Dec 2026): a lead nobody has
 *  qualified yet (FU, or the retired UNKNOWN) is a "New lead", never "Fresh Unqualified Lead" or
 *  "Unknown"; any other its studio name (`name`). */
export function todayStatus(code: string | null | undefined, name: string): string {
	return code === 'FU' || code === 'UNKNOWN' ? 'New lead' : name;
}

/** The queue in call order: the sections that have somebody, each with the rep's own heading.
 *  A section with nobody is left out, so there are no empty boxes. `more` is how many people
 *  there are beyond the ones listed. */
export function queueSections<S extends { key: string; label: string; total: number; items: unknown[] }>(
	sections: S[]
): (S & { heading: string; more: number })[] {
	return sections
		.filter((s) => s.items.length > 0)
		.map((s) => ({ ...s, heading: HEADINGS[s.key] ?? s.label, more: Math.max(0, s.total - s.items.length) }));
}

/** "18 of 50 called". */
export function progressLine(called: number, target: number): string {
	return `${called} of ${target} called`;
}

/** "17 to call today": who is still listed to call (the count that used to sit in the menu). */
export function toCallLine(waiting: number): string {
	return `${waiting} to call today`;
}

/** "14 leads ready": who is listed now, said apart from the day's goal (review 8.5). */
export function readyLine(waiting: number): string {
	return `${waiting} ${waiting === 1 ? 'lead' : 'leads'} ready`;
}

/** "Goal: 50 calls · 18 called": the day's goal, with how far the rep is. */
export function goalLine(called: number, target: number): string {
	return `Goal: ${target} ${target === 1 ? 'call' : 'calls'} · ${called} called`;
}

/** "12 people called", beside "Goal: 50 calls · 30 called" when the calls went to fewer people
 *  than their number (words only, round 6, 2.2); '' when they are the same or not known. */
export function peopleCalledLine(calls: number, people: number | null | undefined): string {
	if (people == null || people <= 0 || people === calls) return '';
	return `${people} ${people === 1 ? 'person' : 'people'} called`;
}

/** "+6 new leads added" when Today is read again with people it did not list before. */
export function addedLine(added: number): string {
	return added > 0 ? `+${added} new ${added === 1 ? 'lead' : 'leads'} added` : '';
}

/** How many of `now`'s people `before` did not list (both lists of person ids). */
export function newlyListed(before: ReadonlySet<string>, now: Iterable<string>): number {
	let n = 0;
	for (const id of now) if (!before.has(id)) n++;
	return n;
}

/** How full the thin bar is, 0 to 100. */
export function progressPercent(called: number, target: number): number {
	if (target <= 0 || called <= 0) return 0;
	return Math.min(100, Math.round((called / target) * 100));
}

/** The Call button of a row (and "Start calling"): open the lead in the calling layout and dial
 *  it. */
export function callHref(personId: string): string {
	return `/sales/people/${personId}?call=1&queue=today`;
}

/** The lead page dials its main number when it was opened with `?call=1`. */
export function shouldAutoCall(params: { get(name: string): string | null }): boolean {
	return params.get('call') === '1';
}

/** A status by its name; empty while the names are not loaded (never the raw code). */
export function statusName(defs: { code: string; label: string }[], code: string): string {
	return defs.find((d) => d.code === code)?.label ?? '';
}

/** Minutes after midnight of "11:20" (the 24-hour clock) or "11:20 am", or null. */
export function clockMinutes(text: string): number | null {
	const m = /^(\d{1,2}):(\d{2})\s*(am|pm)?$/i.exec(text.trim());
	if (!m) return null;
	const h = m[3] ? (Number(m[1]) % 12) + (m[3].toLowerCase() === 'pm' ? 12 : 0) : Number(m[1]);
	return h * 60 + Number(m[2]);
}

/** Their time is worth a word only when it is not the rep's own (a minute apart is the same). */
export function showTheirTime(theirs: string, mine: string): boolean {
	const a = clockMinutes(theirs);
	const b = clockMinutes(mine);
	if (a === null) return false;
	if (b === null) return true;
	const gap = Math.abs(a - b);
	return Math.min(gap, 1440 - gap) > 1;
}

/** The last note as one line. */
export function lastNoteLine(note: string | null | undefined, max = 120): string {
	const line = (note ?? '').replace(/\s+/g, ' ').trim();
	return line.length > max ? `${line.slice(0, max - 1).trimEnd()}…` : line;
}

/** "2 of 5"; nothing until the limit is known and there has been a try. */
export function triesLine(tries: number, max: number | null | undefined): string {
	return tries > 0 && max ? `${tries} of ${max}` : '';
}

/** What a lead called today was set to: "Call back, next action Mon 14 Dec, 10:30". */
export function doneLine(d: { status_label?: string | null; follow_up_on?: string | null; follow_up_time?: string | null }): string {
	if (!d.status_label) return '';
	if (!d.follow_up_on) return d.status_label;
	return `${d.status_label}, next action ${dayAndClock(d.follow_up_on, d.follow_up_time)}`;
}

/** The first person in the queue other than `current`: where Save and next goes after an outcome
 *  logged by hand (the server only says "next" for the wrap-up of a call). */
export function nextAfter(today: { sections: { items: ({ person_id: string } & RowAction)[] }[] }, current: string, at: At = atNow()): string | null {
	for (const s of today.sections) for (const i of s.items) if (i.person_id !== current && !isHeld(i, at)) return i.person_id;
	return null;
}

// ---- A row of the queue (UI redesign, review finding 2) ----

/** What a row of Today is given: the API's item, and the lead's job title when it sends it. */
export interface RowFacts {
	company_name?: string | null;
	job_title?: string | null;
	last_note?: string | null;
	/** "2 days late", "today", "3:30 pm", "attempt 3 of 4", "new", perhaps " · covering for Asha". */
	reason: string;
	local_time: string;
	inside_hours: boolean;
}

const COVERING = /\s*·\s*(covering for .+)$/;

/** The reason without who the rep covers for. */
function bareReason(reason: string): string {
	return reason.replace(COVERING, '').trim();
}

/** The column that says when: "2 days late", "Today", "3:30 pm". Empty for a lead nobody has
 *  called ("new" repeats the heading) and for a try (the detail says "try 2 of 5"). */
export function rowDate(reason: string): string {
	const r = splitCalls(bareReason(reason)).rest;
	if (r === '' || r === 'new' || /^attempt \d+ of \d+$/.test(r) || r.startsWith('Replied ')) return '';
	return r === 'today' ? 'Today' : r;
}

/**
 * The sentence under a row's name. A follow-up: "Lumen Audio · try 2 of 5 · “Liked the mixer
 * film.”". A fresh lead: "Head of Marketing · Brightleaf Appliances · 2:40 pm their time". Their
 * time only when it is not the rep's own (`repZone`, the rep's time zone); a person outside
 * working hours says so. Nothing is invented: what is not known is left out.
 */
export function rowDetail(row: RowFacts, repZone: string, now: Date = new Date()): string {
	const { rest: reason, calls } = splitCalls(bareReason(row.reason));
	const attempt = /^attempt (\d+) of (\d+)$/.exec(reason);
	const fresh = reason === 'new';
	const mine = localTime(repZone, now);
	// Outside working hours is said first, before anything a narrow line could cut (UI audit, 23 Dec:
	// "22:59 their time, outside …" hid the warning on a phone).
	const shown = showTheirTime(row.local_time, mine);
	// Short, so a phone line keeps the time (round 2, 24 Dec: "Outside working hours, 06:17 their tim…").
	const outside = shown && !row.inside_hours ? `Outside their hours · ${row.local_time}` : '';
	const theirs = shown && row.inside_hours ? `${row.local_time} their time` : '';
	const note = lastNoteLine(row.last_note, 90);
	const covering = splitCalls(COVERING.exec(row.reason)?.[1] ?? '').rest;
	// A reply says so first: "Replied on WhatsApp 1 day ago · Nord Home · “Is Thursday good?”".
	const replied = reason.startsWith('Replied ') ? reason : '';
	const parts = replied
		? [replied, row.company_name, theirs, note ? `“${note}”` : '', covering]
		: fresh
		? [row.job_title, row.company_name, theirs, covering]
		: [row.company_name, attempt ? `try ${attempt[1]} of ${attempt[2]}` : '', theirs, note ? `“${note}”` : '', covering];
	return [outside, calls, ...parts].filter(Boolean).join(' · ');
}

/** Whether Today asks for fresh leads when it opens: a rep who takes leads and whose day is short,
 *  looking at their own day and not previewing as someone (the API refuses a write in a preview
 *  with 403, so the page must not make the call). */
export function shouldTopUp(c: { takesLeads: boolean; viewing: boolean; preview: boolean; short: boolean }): boolean {
	return c.takesLeads && !c.viewing && !c.preview && c.short;
}

/** The toast after an outcome logged by hand (round 3, sdr #5: it said only "Outcome saved"):
 *  when the lead is back on the rep's list, from the saved lead's next action. "Back on your list
 *  at 15:00" today, "Back on your list Thursday at 09:00" this week, "Back on your list Tue 5 Jan"
 *  later or with no time; "Outcome saved" when it has no next action still to come. */
export function backOnListText(p: { follow_up_on?: string | null; follow_up_time?: string | null }, today: string): string {
	const on = p.follow_up_on;
	if (!on || on < today) return 'Outcome saved';
	const at = p.follow_up_time ? ` at ${clock(p.follow_up_time)}` : '';
	if (on === today) return at ? `Back on your list${at}` : 'Back on your list today';
	const days = Math.round((Date.parse(`${on}T12:00:00Z`) - Date.parse(`${today}T12:00:00Z`)) / 86_400_000);
	const day = days < 7 ? weekdayName(on) : rowDay(on, today);
	return `Back on your list ${day}${at}`;
}
