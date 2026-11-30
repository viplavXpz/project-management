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

/** The studio's zone: every instant and every "today" in the studio UI is read in it. */
export const STUDIO_ZONE = 'Asia/Kolkata';

const INSTANT = new Intl.DateTimeFormat('en-GB', {
	day: 'numeric',
	month: 'short',
	year: 'numeric',
	hour: '2-digit',
	minute: '2-digit',
	hour12: false,
	timeZone: STUDIO_ZONE
});

/**
 * The one formatter for an instant (QA3B-2): en-GB in IST, "30 Nov 2026, 16:37", for every
 * person on every screen, whatever their browser's zone or language.
 */
export function formatInstant(instant: string | null | undefined): string {
	if (!instant) return '';
	const at = new Date(instant);
	return Number.isNaN(at.getTime()) ? instant : INSTANT.format(at);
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
