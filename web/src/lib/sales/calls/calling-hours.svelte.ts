/**
 * Calling hours (owner's plan of 22 Dec 2026): 9:00 to 19:00 in the lead's own time. Outside them
 * every way of calling a lead asks first, "It is 04:30 for Tom. Call anyway?", and "Not now" does
 * nothing: Call and Alt+C on the lead page, the Call that Today's row opens it with (`?call=1`),
 * "Call with your phone", the number's menu, "Call again" in the outcome and the Inbox's call back.
 * One question, asked here (`askCallingHours`), so no path can skip it.
 *
 * The server decides, so the browser and Today always agree: the lead's detail sends its `zone`
 * (Today's rule) and `calls_from`, set while it is outside calling hours (null inside them, or
 * when calling hours are switched off). The question is asked while `calls_from` is still to
 * come, with the lead's clock read in `zone`. A lead read more than a few minutes ago (a page left
 * open across 19:00), or not read at all (the Inbox), is read again first.
 */
import { confirmAction } from '$lib/ui/confirm.svelte';
import type { MenuItem } from '../types';
import { callingHoursWarning } from '../market';
import { localTime } from '../people/local-time';

/** Who is called, as far as their clock goes: the server's `zone` and `calls_from` (undefined:
 *  not known here, so the lead is read). */
export interface HoursTarget {
	id?: string;
	name: string;
	zone?: string | null;
	calls_from?: string | null;
}

/** Older than this, what a page holds about a lead's hours is read again before a call. */
export const FRESH_MS = 5 * 60_000;

/** The lead's hours as last read, and when: by a page (the lead page notes what it loaded) or
 *  by a re-read here. The newest wins over what a page still holds, so a second press after a
 *  re-read asks with the re-read's answer, never with the page's stale one. */
type Hours = Pick<HoursTarget, 'zone' | 'calls_from'>;
const known = new Map<string, { at: number; hours: Hours }>();

/** A page has just read the lead's detail: its `zone` and `calls_from` are fresh. */
export function noteRead(personId: string, hours: Hours, at: number = Date.now()): void {
	const was = known.get(personId);
	if (!was || was.at <= at) known.set(personId, { at, hours: { zone: hours.zone ?? null, calls_from: hours.calls_from ?? null } });
}

/** `t` with the newest hours known for its lead (what was read here beats a page's older copy). */
function latest(t: HoursTarget): HoursTarget {
	const k = t.id ? known.get(t.id) : undefined;
	return k ? { ...t, ...k.hours } : t;
}

/** Whether what is known about `t`'s hours must be read again first: never read, or read more
 *  than `FRESH_MS` ago. */
export function needsRead(t: HoursTarget, now: number = Date.now()): boolean {
	if (!t.id) return false;
	const k = known.get(t.id);
	if (!k) return true;
	return now - k.at > FRESH_MS;
}

/** The question to ask before calling `t` now, or null: inside calling hours, or calling hours
 *  switched off (`calls_from` null or passed). */
export function hoursQuestion(t: HoursTarget, now: Date = new Date()): string | null {
	if (!t.calls_from) return null;
	const from = Date.parse(t.calls_from);
	if (!Number.isFinite(from) || from <= now.getTime()) return null;
	const time = localTime(t.zone, now);
	return time ? callingHoursWarning(t.name, time) : `It is outside calling hours for ${t.name}. Call anyway?`;
}

/** The lead's zone and calls_from from the server; null when it cannot be read (then nothing is
 *  asked, as with calling hours off: the call is never blocked by a failed read). */
async function readHours(id: string): Promise<Pick<HoursTarget, 'zone' | 'calls_from'> | null> {
	try {
		// Loaded on the first read only: the menus that import this stay light.
		const { api } = await import('$lib/api/client');
		const res = await api(fetch, `/api/sales/people/${id}`);
		if (!res.ok) return null;
		const d = (await res.json()) as { zone?: string | null; calls_from?: string | null };
		const hours = { zone: d.zone ?? null, calls_from: d.calls_from ?? null };
		noteRead(id, hours);
		return hours;
	} catch {
		return null;
	}
}

/** Ask before a call outside calling hours. True: call ("Call anyway", or no question needed). */
export async function askCallingHours(t: HoursTarget, now?: Date): Promise<boolean> {
	let target = latest(t);
	if (t.id && needsRead(t, (now ?? new Date()).getTime())) {
		const read = await readHours(t.id);
		target = read ? { ...t, ...read } : { ...target, calls_from: target.calls_from ?? null };
	}
	const title = hoursQuestion(target, now ?? new Date());
	if (!title) return true;
	return confirmAction({ title, confirmLabel: 'Call anyway', cancelLabel: 'Not now', confirmTestid: 'call-anyway' });
}

/** A call item that asks first. A greyed item stays as it is (it does nothing anyway). */
export function askingFirst(item: MenuItem, t: HoursTarget): MenuItem {
	if (item.disabled) return item;
	return {
		...item,
		run: () =>
			void askCallingHours(t).then((ok) => {
				if (ok) item.run();
			})
	};
}
