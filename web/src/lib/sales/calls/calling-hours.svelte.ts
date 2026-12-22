/**
 * Calling hours (owner's plan of 22 Dec 2026): 9:00 to 19:00 in the lead's own time. Outside them
 * every way of calling a lead asks first, "It is 04:30 for Tom. Call anyway?", and "Not now" does
 * nothing: Call and Alt+C on the lead page, the Call that Today's row opens it with (`?call=1`),
 * "Call with your phone", the number's menu, "Call again" in the outcome and the Inbox's call back.
 * One question, asked here (`askCallingHours`), so no path can skip it.
 *
 * The lead's clock is read in one place (`leadClock`): their stored zone, else their country's
 * main zone, else the country of the number. When the server sends the lead's zone it is passed
 * as `time_zone` and wins.
 */
import { confirmAction } from '$lib/ui/confirm.svelte';
import type { MenuItem } from '../types';
import { callingHoursWarning, insideCallingHours } from '../market';
import { countryOfPhone, leadZone, localTime } from '../people/local-time';

/** Who is called, as far as their clock goes. */
export interface HoursTarget {
	name: string;
	time_zone?: string | null;
	country?: string | null;
	/** The number called: its country, when neither the zone nor the country is known. */
	e164?: string | null;
}

/** Whether the question is asked at all. On; the studio's calling-hours switch sets it. */
export const callingHours = $state({ on: true });

/** Calling hours switched on or off (the studio's setting, once the server sends it). */
export function setCallingHours(on: boolean): void {
	callingHours.on = on;
}

/** The lead's zone and clock now: `time` is "04:30", '' when the zone is not known. */
export function leadClock(t: HoursTarget, now: Date = new Date()): { zone: string | null; time: string } {
	const zone = leadZone(t.time_zone, t.country || countryOfPhone(t.e164));
	return { zone, time: localTime(zone, now) };
}

/** The question to ask before calling `t` now, or null: inside calling hours, the clock unknown,
 *  or calling hours switched off. */
export function hoursQuestion(t: HoursTarget, now: Date = new Date(), on: boolean = callingHours.on): string | null {
	if (!on) return null;
	const { time } = leadClock(t, now);
	if (!time || insideCallingHours(time)) return null;
	return callingHoursWarning(t.name, time);
}

/** Ask before a call outside calling hours. True: call ("Call anyway", or no question needed). */
export async function askCallingHours(t: HoursTarget, now: Date = new Date()): Promise<boolean> {
	const title = hoursQuestion(t, now);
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
