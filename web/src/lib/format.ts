/** Plain `YYYY-MM-DD` dates are studio calendar days: shown as written, never shifted by a zone. */
export function formatDay(day: string | null | undefined): string {
	if (!day) return '';
	const [y, m, d] = day.split('-').map(Number);
	if (!y || !m || !d) return day;
	return new Date(Date.UTC(y, m - 1, d)).toLocaleDateString('en-GB', {
		weekday: 'short',
		day: 'numeric',
		month: 'short',
		year: 'numeric',
		timeZone: 'UTC'
	});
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
let viewerZone: string | null = null;
let zoneSource: () => string | null = () => viewerZone;

/** Set the viewer's zone (an unknown zone name is ignored). */
export function setViewerZone(zone: string | null | undefined): void {
	if (zone && validZone(zone)) viewerZone = zone;
}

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

/** A calendar day moved by whole years (29 Feb moves to 28 Feb in a year without it). */
export function addYears(day: string, years: number): string {
	const [y, m, d] = day.split('-').map(Number);
	const target = y + years;
	const last = new Date(Date.UTC(target, m, 0)).getUTCDate();
	const p = (n: number, w = 2) => String(n).padStart(w, '0');
	return `${p(target, 4)}-${p(m)}-${p(Math.min(d, last))}`;
}

/** Monday and Sunday (`YYYY-MM-DD`) of the studio week containing `today`. */
export function istWeek(today: string): { monday: string; sunday: string } {
	const [y, m, d] = today.split('-').map(Number);
	const base = new Date(Date.UTC(y, m - 1, d));
	const sinceMonday = (base.getUTCDay() + 6) % 7;
	const monday = new Date(base.getTime() - sinceMonday * 86_400_000);
	const sunday = new Date(monday.getTime() + 6 * 86_400_000);
	return { monday: monday.toISOString().slice(0, 10), sunday: sunday.toISOString().slice(0, 10) };
}

export const STAGES = ['setting_up', 'in_production', 'with_client', 'delivered'] as const;
export type Stage = (typeof STAGES)[number];

export const STAGE_LABEL: Record<Stage, string> = {
	setting_up: 'Setting up',
	in_production: 'In production',
	with_client: 'With client',
	delivered: 'Delivered'
};

/** The same stages as the client reads them: "With client" is about them, so it says so. */
export const CLIENT_STAGE_LABEL: Record<Stage, string> = { ...STAGE_LABEL, with_client: 'Waiting on you' };

export const HEALTH_LABEL = { on_track: 'On track', at_risk: 'At risk', late: 'Late' } as const;
export type Health = keyof typeof HEALTH_LABEL;

export const KIND_LABEL = {
	review: 'Client review',
	internal: 'Internal',
	delivery: 'Final delivery'
} as const;

export const STATUS_LABEL = {
	not_started: 'Not started',
	in_progress: 'In progress',
	done: 'Done'
} as const;
