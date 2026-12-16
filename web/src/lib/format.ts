/*
 * THE DATE AND TIME FORMS (UX review 2.2). One clock everywhere: 24-hour ("13:30"). Two forms:
 *  - short, for rows, sentences and pickers: "Sun 13 Dec" for a day, "Sun 13 Dec, 13:30" for a
 *    moment; the year only when it is not this year ("Sun 13 Dec 2027"). `rowDay`, `shortWhen`.
 *  - long, for records (Audit, "Sent …"): "13 Dec 2026, 13:30 IST" with the zone. `formatInstant`.
 * A plain `YYYY-MM-DD` is a calendar day: shown as written, never shifted by a zone.
 * Do not call `toLocaleDateString` / `toLocaleTimeString` in a screen: use these.
 */

/** A calendar day in the short form, "Tue 22 Dec" (the year only when it is not this year). */
export function formatDay(day: string | null | undefined): string {
	return rowDay(day);
}

/** "13:30" from "13:30:00", "13:30" or "9:5". The one clock of the app (24-hour). */
export function clock(hhmm: string | null | undefined): string {
	if (!hhmm) return '';
	const [h, m] = hhmm.split(':').map(Number);
	if (!Number.isFinite(h)) return hhmm;
	return `${String(h).padStart(2, '0')}:${String(Number.isFinite(m) ? m : 0).padStart(2, '0')}`;
}

/** The calendar day (`YYYY-MM-DD`) an instant falls on in `zone`. */
export function dayIn(at: Date, zone: string): string {
	try {
		const p = Object.fromEntries(
			new Intl.DateTimeFormat('en-CA', { year: 'numeric', month: '2-digit', day: '2-digit', timeZone: zone })
				.formatToParts(at)
				.map((x) => [x.type, x.value])
		);
		return `${p.year}-${p.month}-${p.day}`;
	} catch {
		return at.toISOString().slice(0, 10);
	}
}

/** "13:30": the clock in `zone` at an instant. */
export function clockAt(instant: string | Date, zone: string = currentZone()): string {
	const at = instant instanceof Date ? instant : new Date(instant);
	if (Number.isNaN(at.getTime())) return '';
	try {
		return new Intl.DateTimeFormat('en-GB', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23', timeZone: zone }).format(at);
	} catch {
		return '';
	}
}

/** "Sun 13 Dec": the day an instant falls on in `zone`, in the short form. */
export function dayAt(instant: string | Date, zone: string = currentZone(), now: Date = new Date()): string {
	const at = instant instanceof Date ? instant : new Date(instant);
	if (Number.isNaN(at.getTime())) return '';
	return rowDay(dayIn(at, zone), dayIn(now, zone));
}

/** "Sun 13 Dec, 13:30": a moment in the short form, read in `zone` (the viewer's own by default). */
export function shortWhen(instant: string | Date | null | undefined, zone: string = currentZone(), now: Date = new Date()): string {
	if (!instant) return '';
	const at = instant instanceof Date ? instant : new Date(instant);
	if (Number.isNaN(at.getTime())) return typeof instant === 'string' ? instant : '';
	return `${dayAt(at, zone, now)}, ${clockAt(at, zone)}`;
}

/** "Sun 13 Dec, 13:30" from a calendar day and an optional clock time ("13:30:00"). */
export function dayAndClock(day: string | null | undefined, hhmm?: string | null, today?: string): string {
	const d = rowDay(day, today);
	return d && hhmm ? `${d}, ${clock(hhmm)}` : d;
}

/** "Friday" for a calendar day. */
export function weekdayName(day: string): string {
	const [y, m, d] = day.split('-').map(Number);
	if (!y || !m || !d) return day;
	return new Date(Date.UTC(y, m - 1, d, 12)).toLocaleDateString('en-GB', { weekday: 'long', timeZone: 'UTC' });
}

/** "Tue 22 Dec": the year only when it is not the studio's current one. For rows and sentences. */
export function rowDay(day: string | null | undefined, today: string = istToday()): string {
	if (!day) return '';
	const [y, m, d] = day.split('-').map(Number);
	if (!y || !m || !d) return day;
	const text = new Date(Date.UTC(y, m - 1, d))
		.toLocaleDateString('en-GB', { weekday: 'short', day: 'numeric', month: 'short', timeZone: 'UTC' })
		.replace(',', '');
	return today.startsWith(`${y}-`) ? text : `${text} ${y}`;
}

/** The studio's zone: every instant and every "today" in the studio UI is read in it. */
export const STUDIO_ZONE = 'Asia/Kolkata';

/** The zone the viewer reads times in: their stored zone, else the browser's. Set once on the client. */
let zoneSource: () => string | null = () => null;

/** Let a reactive store supply the zone, so screens redraw when it becomes known after hydration. */
export function useZoneSource(source: () => string | null): void {
	zoneSource = source;
}

function validZone(zone: string): boolean {
	try {
		new Intl.DateTimeFormat('en-GB', { timeZone: zone });
		return true;
	} catch {
		return false;
	}
}

/** The zone times are shown in right now (IST until the viewer's own is known, e.g. on the server). */
export function currentZone(): string {
	return zoneSource() ?? STUDIO_ZONE;
}

const FORMATTERS = new Map<string, Intl.DateTimeFormat>();
function formatterFor(zone: string): Intl.DateTimeFormat {
	let f = FORMATTERS.get(zone);
	if (!f) {
		f = new Intl.DateTimeFormat('en-GB', {
			day: 'numeric',
			month: 'short',
			year: 'numeric',
			hour: '2-digit',
			minute: '2-digit',
			hourCycle: 'h23',
			timeZoneName: 'short',
			timeZone: zone
		});
		FORMATTERS.set(zone, f);
	}
	return f;
}

/** The short zone name ("IST", "PST"; "GMT+1" where there is no common abbreviation). */
function zoneName(at: Date, zone: string): string {
	// Chrome on Windows reports India by its old name.
	if (zone === STUDIO_ZONE || zone === 'Asia/Calcutta') return 'IST';
	const name = new Intl.DateTimeFormat('en-US', { timeZoneName: 'short', timeZone: zone })
		.formatToParts(at)
		.find((p) => p.type === 'timeZoneName')?.value;
	return name ?? zone;
}

/** The deadline every client turn ends at, written once so every screen says it the same way. */
export const IST_DEADLINE = '18:00 IST';

/**
 * The one formatter for an instant (SPEC-5): the viewer's own zone with its label,
 * "30 Nov 2026, 16:37 IST" or "30 Nov 2026, 03:07 PST".
 */
export function formatInstant(instant: string | null | undefined, zone: string = currentZone()): string {
	if (!instant) return '';
	const at = new Date(instant);
	if (Number.isNaN(at.getTime())) return instant;
	const parts = formatterFor(zone).formatToParts(at);
	const get = (t: string) => parts.find((p) => p.type === t)?.value ?? '';
	return `${get('day')} ${get('month')} ${get('year')}, ${get('hour')}:${get('minute')} ${zoneName(at, zone)}`;
}

const IST_PARTS = new Intl.DateTimeFormat('en-CA', {
	year: 'numeric',
	month: '2-digit',
	day: '2-digit',
	timeZone: STUDIO_ZONE
});

/** Today's calendar day in the studio's zone (IST), as `YYYY-MM-DD` (P-15, C-10: via Intl, not a fixed offset). */
export function istToday(now: Date = new Date()): string {
	const parts = Object.fromEntries(IST_PARTS.formatToParts(now).map((p) => [p.type, p.value]));
	return `${parts.year}-${parts.month}-${parts.day}`;
}

/** The studio's calendar day (IST) an instant falls on: its first ten characters are the UTC day,
 *  which is the day before between 00:00 and 05:30 in India. */
export function instantDay(instant: string): string {
	return istToday(new Date(instant));
}

const IST_CLOCK = new Intl.DateTimeFormat('en-GB', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23', timeZone: STUDIO_ZONE });

/** "10:05": the studio's clock (IST) at an instant. */
export function istTime(instant: string): string {
	return IST_CLOCK.format(new Date(instant));
}

/** A calendar day moved by whole years (29 Feb moves to 28 Feb in a year without it). */
export function addYears(day: string, years: number): string {
	const [y, m, d] = day.split('-').map(Number);
	const target = y + years;
	const last = new Date(Date.UTC(target, m, 0)).getUTCDate();
	const p = (n: number, w = 2) => String(n).padStart(w, '0');
	return `${p(target, 4)}-${p(m)}-${p(Math.min(d, last))}`;
}

export const STAGES = ['setting_up', 'in_production', 'with_client', 'delivered'] as const;
export type Stage = (typeof STAGES)[number];

export const STAGE_LABEL: Record<Stage, string> = {
	setting_up: 'Setting up',
	in_production: 'In production',
	with_client: 'With client',
	delivered: 'Delivered'
};


export const HEALTH_LABEL = { on_track: 'On track', at_risk: 'At risk', late: 'Late' } as const;
export type Health = keyof typeof HEALTH_LABEL;

export const KIND_LABEL = {
	review: 'Review',
	internal: 'Internal',
	delivery: 'Final delivery'
} as const;

export const STATUS_LABEL = {
	not_started: 'Not started',
	in_progress: 'In progress',
	done: 'Done'
} as const;
