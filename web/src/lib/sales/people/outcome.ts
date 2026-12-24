/** The outcome form on the lead page (sales redesign, Part 3): its keys, its follow-up chips,
 *  what Save and next sends, and the sentence when a save is refused. Pure, so it runs in the unit
 *  tests; `OutcomeForm.svelte` draws it. */
import { laterTodayBody } from '../followups';
import { repZone } from '../rep-zone';
import type { PendingWrapUp } from '../wrapup.svelte';
import { addDays, wallClock } from './status-picker';
import type { SetStatusBody } from './types';
import { bodyFor } from './wrapup-form';

export type OutcomeAction =
	| { type: 'status'; index: number }
	| { type: 'tomorrow' }
	| { type: 'later' }
	| { type: 'save' };

interface KeyLike {
	key: string;
	ctrlKey: boolean;
	metaKey: boolean;
	altKey: boolean;
	shiftKey: boolean;
}

/** How many quick statuses have a number key. */
export const NUMBERED = 6;

/** The keys of the form: 1 to 6 pick a quick status, T is tomorrow, L is later today, Ctrl+Enter
 *  saves anywhere. In a text field only Ctrl+Enter counts, so typing a remark is never read as a
 *  command. Plain Enter saves too (screen review 07, ruling 3) when `enterSaves` is said: a status
 *  is chosen, and the focus is on a status button or on the form itself, not in the remark box and
 *  not on another button (Enter then presses that button). */
export function outcomeKey(e: KeyLike, inText: boolean, enterSaves = false): OutcomeAction | null {
	if (e.key === 'Enter' && (e.ctrlKey || e.metaKey) && !e.altKey) return { type: 'save' };
	if (e.key === 'Enter' && enterSaves && !inText && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey) return { type: 'save' };
	if (inText || e.ctrlKey || e.metaKey || e.altKey) return null;
	if (/^[1-6]$/.test(e.key)) return { type: 'status', index: Number(e.key) - 1 };
	const k = e.key.toLowerCase();
	if (k === 't') return { type: 'tomorrow' };
	if (k === 'l') return { type: 'later' };
	return null;
}

/** Escape never throws away an outcome: it is ignored while one waits or has been typed, and
 *  closes a form opened by hand that is still empty. */
export function escapeAction(s: { pending: boolean; dirty: boolean }): 'ignore' | 'close' {
	return s.pending || s.dirty ? 'ignore' : 'close';
}

/** Close (the X, the phone sheet's Close) never throws away an outcome either (audit 23 Dec): where
 *  Escape would be ignored, it asks "Close without saving?" first; an empty form just closes. */
export function closeAction(s: { pending: boolean; dirty: boolean }): 'ask' | 'close' {
	return escapeAction(s) === 'ignore' ? 'ask' : 'close';
}

/** Where the focus is when Enter is pressed in the form: on the chosen status's button, on
 *  another status's button, on any other control, or elsewhere in the form (its heading, a gap). */
export type EnterFocus = 'chosen' | 'status' | 'control' | 'form';

/** Does a plain Enter save (`ready`: a status is chosen, or "Later today")? Only on the chosen
 *  status or the form itself. On a status that is not chosen Enter presses that button, choosing
 *  it, and never saves the one chosen before (audit 23 Dec: with "Call back" chosen, Tab to "Not
 *  interested" and Enter saved "Call back"). Ctrl+Enter saves anywhere ([`outcomeKey`]). */
export function enterSaves(focus: EnterFocus, ready: boolean): boolean {
	return ready && (focus === 'chosen' || focus === 'form');
}

/** The key shown as a small hint beside each of `count` quick statuses. */
export function statusKeys(count: number): string[] {
	return Array.from({ length: Math.min(count, NUMBERED) }, (_, i) => String(i + 1));
}

export interface FollowChip {
	id: 'later' | 'tomorrow' | 'three' | 'week';
	label: string;
	date: string;
	/** Later today: the server picks the time (the sales lead's setting). */
	later: boolean;
}

/** Later today, Tomorrow, 3 days, Next week. ("Pick" is the date picker beside them.) */
export function followChips(today: string): FollowChip[] {
	return [
		{ id: 'later', label: 'Later today', date: today, later: true },
		{ id: 'tomorrow', label: 'Tomorrow', date: addDays(today, 1), later: false },
		{ id: 'three', label: '3 days', date: addDays(today, 3), later: false },
		{ id: 'week', label: 'Next week', date: addDays(today, 7), later: false }
	];
}

/** The server's "Later today" when the browser must say the time itself (an outcome logged by
 *  hand: the server sets one only after a connected call). Its defaults: 3 hours on
 *  (`day.later_today`) inside working hours of 9:00 to 18:00. */
export const LATER_TODAY_HOURS = 3;
const DAY_START = '09:00';
const DAY_END = '18:00';

/** The call-back "Later today" sets on the rep's clock (`zone`), as the server's `later_today`
 *  does: `hours` from `now`, to the minute; before the day starts, its start; past its end (or
 *  past midnight), the next morning. The server also skips days off, which the browser does not
 *  know: a lead logged by hand on Saturday evening comes back on Sunday morning. */
export function laterTodayAt(now: Date, zone: string, hours = LATER_TODAY_HOURS): { on: string; time: string } {
	const today = wallClock(now.toISOString(), zone).day;
	const target = wallClock(new Date(now.getTime() + hours * 3_600_000).toISOString(), zone);
	if (target.day === today && target.time < DAY_END) return { on: today, time: target.time < DAY_START ? DAY_START : target.time };
	return { on: addDays(today, 1), time: DAY_START };
}

export type SavePlan =
	| { kind: 'wrapup'; body: Record<string, unknown> }
	| { kind: 'manual'; status: SetStatusBody | null; note: string };

/** What Save and next sends. After a call it is the wrap-up of that call. Logged by hand (no call)
 *  it sets the status and adds the remark as a note; "Later today" is then a call-back with a time
 *  ([`laterTodayAt`], on the rep's clock: `now` and `zone`, by default the rep's own). Without
 *  the time it was due all day: top of Priority, ticked as worked, never offered again, and "1 day
 *  late" tomorrow (round 2, 24 Dec). */
export function savePlan(i: {
	pending: Pick<PendingWrapUp, 'callId' | 'source' | 'key'> | null;
	form: 'no_answer' | 'connected';
	status: SetStatusBody | null;
	later: boolean;
	remark: string;
	today: string;
	now?: Date;
	zone?: string;
}): SavePlan {
	if (i.pending) {
		if (i.later) return { kind: 'wrapup', body: laterTodayBody(i.pending, i.remark) };
		return { kind: 'wrapup', body: bodyFor(i.pending, i.form, { status: i.status, remark: i.remark }, null) };
	}
	if (!i.later) return { kind: 'manual', status: i.status, note: i.remark.trim() };
	const at = laterTodayAt(i.now ?? new Date(), i.zone ?? repZone.zone);
	return { kind: 'manual', status: { code: 'CB', follow_up_on: at.on, follow_up_time: at.time }, note: i.remark.trim() };
}

/** Save and next is off while a save runs, and until something is chosen (except for an
 *  unanswered call, which is one press). */
export function saveReady(i: { form: 'no_answer' | 'connected'; hasStatus: boolean; later: boolean; saving: boolean }): boolean {
	if (i.saving) return false;
	return i.form === 'no_answer' || i.hasStatus || i.later;
}

/** The words beside a greyed Save and next: what is missing. Nothing while it can be pressed or
 *  while a save runs. `missing` is the status form's own sentence ("Pick the day to follow up."). */
export function saveWhy(i: { form: 'no_answer' | 'connected'; ready: boolean; saving: boolean; missing: string | null }): string {
	if (i.ready || i.saving) return '';
	if (i.missing) return i.missing;
	return i.form === 'connected' ? 'Choose a status first.' : '';
}

/** The plain sentence for a save the server refused because of the status. */
export function refusalText(code: string): string | null {
	if (code === 'status_gone') return 'That status was removed. Pick another.';
	return null;
}

export interface Draft {
	code: string | null;
	remark: string;
	followOn: string;
	followTime: string;
	later: boolean;
}

/** After a refusal for a removed status only the status is dropped: the remark, the day and the
 *  time the rep typed stay. */
export function afterRefusal(draft: Draft, code: string): Draft {
	return code === 'status_gone' ? { ...draft, code: null } : draft;
}

/** Where an outcome left unsaved is asked for again (a reload, signing in on another device): the
 *  lead it belongs to, from anywhere except that lead, sign-in and the sales settings pages (Sales
 *  settings, and the Google connection a person comes back to from Google). */
export function restoreTarget(pending: { personId: string } | null, path: string): string | null {
	if (!pending) return null;
	const to = `/sales/people/${pending.personId}`;
	if (path === to || path.startsWith('/sign-in') || path.startsWith('/settings/sales') || path.startsWith('/settings/email')) return null;
	return to;
}

/** One grey line under the chosen status, so a wrong tap is not a surprise (screen review 07):
 *  what saving it will do. Nothing for a status that only sets itself. */
export function statusNote(def: { code?: string; needs_follow_up: boolean; lane: 'working' | 'meeting' | 'closed' }): string {
	if (def.lane === 'closed') return 'Saving closes this lead and takes it out of your queue.';
	if (def.lane === 'meeting') return 'Pick the meeting day below.';
	// The words follow the outcome (review 8.9): only a call-back is "to call back".
	if (def.needs_follow_up) return def.code === 'CB' ? 'Pick the day to call back below.' : 'Pick the next action’s day below.';
	return '';
}

/** The words of the save button (review 8.6): "Save change" when changing an outcome, "Save and
 *  next" in the calling queue (it goes to the next lead), else "Save" (the page stays). */
export function saveLabel(i: { editing: boolean; queued: boolean }): string {
	if (i.editing) return 'Save change';
	return i.queued ? 'Save and next' : 'Save';
}

/** After a meeting was booked from the form, only a meeting status keeps the lead and the
 *  calendar in step: anything else is refused with the reason (review, 17 Dec). */
export function bookedPick(bookedAt: string | null, def: { lane: string }): string | null {
	if (!bookedAt || def.lane === 'meeting') return null;
	return 'A meeting is booked on the calendar, so the status stays a meeting status. To change it, cancel the meeting on the lead page first.';
}

/** The "Also" row's Book meeting: not while a meeting status waits for its own Book meeting,
 *  after a booking from the form, or when the lead already has a meeting booked. */
export function extrasBook(chosen: { lane: string } | null, bookedAt: string | null, meetingId: string | null | undefined): boolean {
	return !bookedAt && chosen?.lane !== 'meeting' && !meetingId;
}
