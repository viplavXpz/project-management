/**
 * The calling layout's queue (UI redesign, Part 4): Today's list as one queue beside the lead
 * page, opened from Today (`?queue=today`). Pure, so the unit tests run it; `queue-feed.svelte.ts`
 * reads Today and keeps the rows, `QueueColumn.svelte` draws them.
 *
 * The queue is Today's sections in Today's order (`queueSections`), then the people called today
 * that no section lists any more ("Done today", last, as Today shows them). A lead worked for now
 * is ticked: called (or saved here) after it came into its section, so a call-back promised this
 * morning for 16:00 is still to call (audit 23 Dec; the server's `worked`). Read again on Today's live hints, the column keeps its order under the rep: a lead
 * called now stays where it was, ticked; a lead that left the list (moved to another rep, parked,
 * called by a colleague covering) leaves the column.
 */
import { actionLabel, atNow, isHeld, queueSections, splitCalls, todayStatus, type At, type RowAction } from './today';

export interface QueueRow {
	/** The person's id. */
	id: string;
	name: string;
	company: string | null;
	/** The heading of Today's section it was listed under ("New leads", "Try again", "Done today"). */
	section: string;
	/** The lead's status as Today shows it beside the name ("Call Back"; "New lead" for FU), for
	 *  a lead still to call (23 Dec 2026). */
	status?: string;
	/** Worked for now: called after it came into its section (or its outcome saved here since). */
	done: boolean;
	/** When it came into its section (the server's `listed_since`): a timed call-back at its time,
	 *  a reply when it came, else the start of the day. An outcome saved here before it does not
	 *  tick it. */
	since?: string;
	/** Outside the lead's calling hours (a Call only): shown muted, never offered as the next one. */
	held?: boolean;
	/** A held lead: when it may be called (an instant), for "Next calls from 14:30 your time". */
	calls_from?: string;
	/** Why this lead is due, short, for the right of the row: "11:30 am" (a timed call-back),
	 *  "try 2 of 5", "2 days late". Missing for a fresh lead (the heading says so) and a done one. */
	reason?: string;
}

/** The server's reason for a row of Today as the rep reads it in a narrow column: "attempt 2 of 5"
 *  is "try 2 of 5", "today" is "Today"; "new" says nothing (the "New leads" heading and the
 *  status do); who the rep covers for is left to the table. */
export function queueReason(reason: string | null | undefined): string {
	const { rest, calls } = splitCalls((reason ?? '').replace(/\s*·\s*covering for [^·]+/, '').trim());
	return [shortReason(rest), calls].filter(Boolean).join(' · ');
}

function shortReason(bare: string): string {
	// "Replied on WhatsApp 1 day ago" under the Replied heading: "WhatsApp, 1 day ago".
	const replied = /^Replied (?:on WhatsApp|by email) (.+)$/.exec(bare);
	if (replied) return `${bare.includes('WhatsApp') ? 'WhatsApp' : 'email'}, ${replied[1]}`;
	const attempt = /^attempt (\d+) of (\d+)$/.exec(bare);
	if (attempt) return `try ${attempt[1]} of ${attempt[2]}`;
	if (bare === '' || bare === 'new') return '';
	return bare === 'today' ? 'Today' : bare;
}

export interface QueuePosition {
	/** 1-based; 0 when the lead is not in the queue. */
	index: number;
	total: number;
	/** The first lead not done after this one, else the first not done before it, else null. */
	next: QueueRow | null;
}

/** The address parameter of the calling layout. */
export const QUEUE_PARAM = 'queue';
export const QUEUE_TODAY = 'today';
/** The column folded for this tab's session (`sessionStorage`). */
export const QUEUE_FOLD_KEY = 'xp.queue.folded';
export const DONE_HEADING = 'Done today';

type Item = {
	person_id: string;
	name: string;
	company_name?: string | null;
	reason?: string | null;
	status?: string | null;
	status_label?: string | null;
	/** The server's word on whether the rep has worked the lead for now (audit 23 Dec). */
	worked?: boolean | null;
	listed_since?: string | null;
} & RowAction;
type Listed = {
	sections: { key: string; label: string; total: number; items: Item[] }[];
	done_today?: Item[];
};

/** Today's list as one queue, in Today's order. A row is held when its action is a Call and its
 *  `calls_from` is still to come (`at`: the rep's day and now). */
export function queueOf(today: Listed, at: At = atNow()): QueueRow[] {
	const called = new Set((today.done_today ?? []).map((d) => d.person_id));
	const rows: QueueRow[] = [];
	const listed = new Set<string>();
	for (const s of queueSections(today.sections)) {
		for (const i of s.items) {
			if (listed.has(i.person_id)) continue;
			listed.add(i.person_id);
			// The server says whether the lead is worked for now; an older answer only had the calls.
			const done = i.worked ?? called.has(i.person_id);
			const why = done ? '' : queueReason(i.reason);
			const status = done || !i.status ? '' : todayStatus(i.status, i.status_label || i.status);
			rows.push({ id: i.person_id, name: i.name, company: i.company_name ?? null, section: s.heading, done, ...(status ? { status } : {}), ...(why ? { reason: why } : {}), ...(!done && isHeld(i, at) ? { held: true, calls_from: i.calls_from! } : {}), ...(i.listed_since ? { since: i.listed_since } : {}) });
		}
	}
	for (const d of today.done_today ?? []) {
		if (listed.has(d.person_id)) continue;
		listed.add(d.person_id);
		rows.push({ id: d.person_id, name: d.name, company: d.company_name ?? null, section: DONE_HEADING, done: true });
	}
	return rows;
}

/** Where `id` is in the queue and who comes next. */
export function position(queue: QueueRow[], id: string): QueuePosition {
	const at = queue.findIndex((r) => r.id === id);
	const open = (r: QueueRow) => !r.done && !r.held && r.id !== id;
	const after = at >= 0 ? queue.slice(at + 1) : queue;
	const before = at >= 0 ? queue.slice(0, at) : [];
	return { index: at + 1, total: queue.length, next: after.find(open) ?? before.find(open) ?? null };
}

/** The phone's line under the header: "4 of 14 · Next: Pooja Reddy", "14 of 14 · Last one"; for
 *  a lead no longer in the list only who is next. */
export function queueLine(p: QueuePosition): string {
	if (p.index === 0) return p.next ? `Next: ${p.next.name}` : '';
	return `${countLine(p)} · ${p.next ? `Next: ${p.next.name}` : 'Last one'}`;
}

/** The column's count: "4 of 14"; nothing for a lead no longer in the list. */
export function countLine(p: QueuePosition): string {
	return p.index === 0 ? '' : `${p.index} of ${p.total}`;
}

/** "That was the last one for today.": the open lead is done (or no longer listed) and no other
 *  lead waits. */
export function finished(queue: QueueRow[], id: string): boolean {
	const here = queue.find((r) => r.id === id);
	return (!here || here.done) && position(queue, id).next === null;
}

/** Nobody else can be called now but leads are held for their calling hours: the first moment
 *  one may be called (its `calls_from`), for "No one else can be called now. Next calls from
 *  14:30 your time."; null when none is held. */
export function heldUntil(queue: QueueRow[], id: string): string | null {
	let first: string | null = null;
	for (const r of queue) {
		if (r.id === id || r.done || !r.held || !r.calls_from) continue;
		if (first === null || Date.parse(r.calls_from) < Date.parse(first)) first = r.calls_from;
	}
	return first;
}

/**
 * The column read again: `prev`'s order is kept for the leads still there, with their new name
 * and tick; a lead gone from `fresh` leaves unless it was saved here (`saved`, kept ticked) or
 * is asked to stay (`keep`, kept as it was: the feed's memory of every lead's place); a new lead
 * goes after the one Today lists before it.
 */
export function mergeQueue(
	prev: QueueRow[],
	fresh: QueueRow[],
	saved: ReadonlySet<string> = new Set(),
	keep: ReadonlySet<string> = new Set()
): QueueRow[] {
	const byId = new Map(fresh.map((r) => [r.id, r]));
	const out: QueueRow[] = [];
	for (const p of prev) {
		const f = byId.get(p.id);
		if (f) out.push({ ...p, name: f.name, company: f.company, reason: f.reason, held: f.held, calls_from: f.calls_from, since: f.since, done: f.done || saved.has(p.id) });
		else if (saved.has(p.id)) out.push({ ...p, done: true });
		else if (keep.has(p.id)) out.push(p);
	}
	const kept = new Set(out.map((r) => r.id));
	let after: string | null = null;
	for (const f of fresh) {
		if (!kept.has(f.id)) {
			const at = after === null ? 0 : out.findIndex((r) => r.id === after) + 1;
			out.splice(at, 0, { ...f, done: f.done || saved.has(f.id) });
			kept.add(f.id);
		}
		after = f.id;
	}
	return out;
}

/**
 * The leads saved here (`saved`: when each was saved, in ms) that count as done now, by Today's
 * last answer (`fresh`): one Today no longer lists, and one saved after it came into its section.
 * A call-back saved this morning for 16:00 is in Timed call-backs since 16:00, so the morning's
 * save does not tick it and Save and next comes back to it (audit 23 Dec).
 */
export function savedDone(saved: ReadonlyMap<string, number>, fresh: readonly QueueRow[]): Set<string> {
	const byId = new Map(fresh.map((r) => [r.id, r]));
	const out = new Set<string>();
	for (const [id, at] of saved) {
		const since = byId.get(id)?.since;
		const from = since ? Date.parse(since) : NaN;
		if (Number.isNaN(from) || at >= from) out.add(id);
	}
	return out;
}

/** A lead in the calling layout. */
export function queueHref(personId: string): string {
	return `/sales/people/${personId}?${QUEUE_PARAM}=${QUEUE_TODAY}`;
}

/** A Today row's main button (CRM feedback, 14 Dec): a due Email or WhatsApp next action opens
 *  the lead on that tab, ready to write, and never dials; anything else is Call. */
export function actionHref(
	row: { id: string; follow_up_on?: string | null; follow_up_action?: string | null; replied_on?: string | null },
	today: string
): { href: string; label: 'Call' | 'Email' | 'WhatsApp' } {
	const label = actionLabel(row, today);
	// A reply is answered where it came (D1).
	if (row.replied_on === 'whatsapp') return { href: `${queueHref(row.id)}&tab=whatsapp&compose=1`, label };
	if (row.replied_on === 'email') return { href: `${queueHref(row.id)}&tab=email`, label };
	if (label === 'Email') return { href: `${queueHref(row.id)}&tab=email&compose=followup`, label };
	if (label === 'WhatsApp') return { href: `${queueHref(row.id)}&tab=whatsapp&compose=1`, label };
	// The lead page asks first outside the lead's calling hours, before it dials.
	return { href: `/sales/people/${row.id}?call=1&${QUEUE_PARAM}=${QUEUE_TODAY}`, label };
}

/** The lead page was opened from Today: it shows the queue. */
export function inQueue(params: { get(name: string): string | null }): boolean {
	return params.get(QUEUE_PARAM) === QUEUE_TODAY;
}

/** The address is a lead page in the calling layout (a lead opened from Today). */
export function inCallingLayout(url: { pathname: string; searchParams: { get(name: string): string | null } }): boolean {
	return /^\/sales\/people\/[^/]+\/?$/.test(url.pathname) && inQueue(url.searchParams);
}

/** The column folded in this tab's session (false where it cannot be read). */
export function queueFoldKept(): boolean {
	try {
		return typeof sessionStorage !== 'undefined' && sessionStorage.getItem(QUEUE_FOLD_KEY) === 'true';
	} catch {
		return false;
	}
}
