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

/** Instants are shown in the viewer's own time zone. */
export function formatInstant(instant: string | null | undefined): string {
	if (!instant) return '';
	return new Date(instant).toLocaleString(undefined, {
		day: 'numeric',
		month: 'short',
		year: 'numeric',
		hour: 'numeric',
		minute: '2-digit'
	});
}

/** Today's calendar day in the studio's zone (IST), as `YYYY-MM-DD`. */
export function istToday(now: Date = new Date()): string {
	const ist = new Date(now.getTime() + 5.5 * 3600 * 1000);
	return ist.toISOString().slice(0, 10);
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
