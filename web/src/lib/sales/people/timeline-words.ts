/** The words of a timeline line, for any kind the server sends (a kind this page does not know reads as a neutral "Update"). */
const KIND_LABEL: Record<string, string> = {
	note: 'Note',
	status: 'Status',
	owner: 'Moved',
	change: 'Changed',
	import: 'Import',
	meeting: 'Meeting',
	whatsapp: 'WhatsApp',
	email: 'Email',
	call: 'Call',
	onboarded: 'Onboarded'
};

export const entryLabel = (kind: string): string => KIND_LABEL[kind] ?? 'Update';

/** The line: the server's own words ("Follow-up set to Mon 14 Dec"); a plain fallback when there are none. */
export function entryLine(i: { kind: string; summary?: string | null; data?: Record<string, unknown> }): string {
	const s = (i.summary ?? '').trim();
	if (s) return s;
	if (i.kind === 'owner') return 'Moved to another rep.';
	if (i.kind === 'change') {
		const f = typeof i.data?.field === 'string' ? i.data.field.replace(/_/g, ' ') : '';
		return f ? `${f.charAt(0).toUpperCase()}${f.slice(1)} changed.` : 'Something was changed.';
	}
	return 'Updated.';
}

/**
 * A history row's time in short words (screen review 07): "Today 11:09 pm", "Yesterday 11:09 pm",
 * "Sat 12 Dec, 11:09 pm", and with the year only for another year. The full time with its zone
 * stays in the row's title. `zone` is the viewer's own.
 */
export function shortWhen(instant: string, zone: string, now: Date = new Date()): string {
	const at = new Date(instant);
	if (Number.isNaN(at.getTime())) return instant;
	const day = (d: Date) => new Intl.DateTimeFormat('en-CA', { year: 'numeric', month: '2-digit', day: '2-digit', timeZone: zone }).format(d);
	const clock = new Intl.DateTimeFormat('en-GB', { hour: 'numeric', minute: '2-digit', hour12: true, timeZone: zone }).format(at).replace(/\s*(am|pm)/i, (_, m: string) => ` ${m.toLowerCase()}`);
	const was = day(at);
	if (was === day(now)) return `Today ${clock}`;
	if (was === day(new Date(now.getTime() - 86_400_000))) return `Yesterday ${clock}`;
	const sameYear = was.slice(0, 4) === day(now).slice(0, 4);
	const date = new Intl.DateTimeFormat('en-GB', { weekday: 'short', day: 'numeric', month: 'short', ...(sameYear ? {} : { year: 'numeric' }), timeZone: zone }).format(at).replace(',', '');
	return `${date}, ${clock}`;
}
