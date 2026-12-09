/**
 * The rep's own time zone (design §3: "each rep has a time zone"; review P10, C4). Meeting times
 * typed by the rep, the follow-up shortcuts, the earliest day a picker allows and "Comes back on…"
 * are all read in it, never in India's.
 *
 * It comes from the rep's day settings, which the API sends with Today (`time_zone`). Until that
 * answer has arrived (or from an API that does not send it yet), it is the browser's zone, the
 * one Book meeting has always used, so both ways of setting a meeting agree.
 *
 * Plain state made reactive with `createSubscriber` (no runes), so the unit tests run it.
 */
import { createSubscriber } from 'svelte/reactivity';

function valid(zone: unknown): zone is string {
	if (typeof zone !== 'string' || !zone) return false;
	try {
		new Intl.DateTimeFormat('en-GB', { timeZone: zone });
		return true;
	} catch {
		return false;
	}
}

function browserZone(): string {
	try {
		const z = Intl.DateTimeFormat().resolvedOptions().timeZone;
		if (valid(z)) return z === 'Asia/Calcutta' ? 'Asia/Kolkata' : z;
	} catch {
		// Fall through.
	}
	return 'Asia/Kolkata';
}

/** The calendar day (`YYYY-MM-DD`) it is in `zone` at `now`. */
export function zonedToday(zone: string, now: Date = new Date()): string {
	const parts = Object.fromEntries(
		new Intl.DateTimeFormat('en-CA', { year: 'numeric', month: '2-digit', day: '2-digit', timeZone: zone })
			.formatToParts(now)
			.map((p) => [p.type, p.value])
	);
	return `${parts.year}-${parts.month}-${parts.day}`;
}

/** The rep's zone in a Today answer, or null when it has none (or a name no browser knows). */
export function zoneFromToday(today: { time_zone?: string | null }): string | null {
	return valid(today.time_zone) ? today.time_zone : null;
}

let known: string | null = null;
let changed: (() => void) | null = null;
const subscribe = createSubscriber((update) => {
	changed = update;
	return () => {
		changed = null;
	};
});

export const repZone = {
	/** The rep's zone: from their day settings once known, else the browser's. */
	get zone(): string {
		subscribe();
		return known ?? browserZone();
	},
	/** Today in the rep's zone. */
	today(now: Date = new Date()): string {
		return zonedToday(this.zone, now);
	},
	/** Take the zone from the rep's day settings; an unknown name is ignored. */
	set(zone: string | null | undefined): void {
		if (!valid(zone) || zone === known) return;
		known = zone;
		changed?.();
	}
};
