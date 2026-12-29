/** "My numbers": the end-of-day report a rep sends on WhatsApp, and the dashboard's sums. Pure,
 *  so it is tested without a page. */

const MONTHS = [
	'January', 'February', 'March', 'April', 'May', 'June',
	'July', 'August', 'September', 'October', 'November', 'December'
];

export interface Report {
	/** `YYYY-MM-DD`. */
	day: string;
	dials: number;
	connected: number;
	/** Every status in the studio's order, with its count of the day's calls. */
	statuses: { code: string; count: number }[];
	/** Emails sent that day, meeting reminders aside. */
	emails_sent?: number;
}

/** 1st, 2nd, 3rd, 4th, 11th, 21st. */
export function ordinal(n: number): string {
	const teen = n % 100 >= 11 && n % 100 <= 13;
	const end = teen ? 'th' : (['th', 'st', 'nd', 'rd'][n % 10] ?? 'th');
	return `${n}${end}`;
}

/** "21st December 2026" from `YYYY-MM-DD`. */
export function reportDate(day: string): string {
	const [y, m, d] = day.split('-').map(Number);
	return `${ordinal(d)} ${MONTHS[m - 1]} ${y}`;
}

/** The text "Copy for WhatsApp" copies: each status the day's calls ended in on its own line; a
 *  status with 0 is left out (the owner, 23 Dec). Dialled and connected always show. */
export function reportText(r: Report): string {
	return [
		`${reportDate(r.day)} Report:`,
		`Calls Dialed : ${r.dials}`,
		`Connected Calls: ${r.connected}`,
		...r.statuses.filter((s) => s.count > 0).map((s) => `${s.code}: ${s.count}`),
		...(r.emails_sent ? [`Emails sent: ${r.emails_sent}`] : [])
	].join('\n');
}

/** "40%"; "–" when there is nothing to take it of. */
export function share(part: number, of: number): string {
	return of === 0 ? '–' : `${Math.round((part / of) * 100)}%`;
}

/** Talk time as "45 sec", "12 min" or "1 h 05 min". */
export function duration(seconds: number): string {
	if (seconds < 60) return `${seconds} sec`;
	const minutes = Math.round(seconds / 60);
	if (minutes < 60) return `${minutes} min`;
	return `${Math.floor(minutes / 60)} h ${String(minutes % 60).padStart(2, '0')} min`;
}

/** A change against the period before: "+3", "-2" or "same". */
export function change(now: number, before: number): string {
	const d = now - before;
	return d === 0 ? 'same' : d > 0 ? `+${d}` : String(d);
}
