/** Words and checks for a rep's day settings. */

export const WEEKDAYS: [number, string, string][] = [
	[1, 'Mon', 'Monday'],
	[2, 'Tue', 'Tuesday'],
	[3, 'Wed', 'Wednesday'],
	[4, 'Thu', 'Thursday'],
	[5, 'Fri', 'Friday'],
	[6, 'Sat', 'Saturday'],
	[7, 'Sun', 'Sunday']
];

/** "Mon to Fri", "Mon to Sat", "Mon, Wed, Fri". */
export function daysText(days: number[]): string {
	const d = [...new Set(days)].sort((a, b) => a - b);
	if (d.length === 0) return 'No working days';
	const short = (n: number) => WEEKDAYS[n - 1]?.[1] ?? String(n);
	const run = d.every((n, i) => i === 0 || n === d[i - 1] + 1);
	if (run && d.length >= 3) return `${short(d[0])} to ${short(d[d.length - 1])}`;
	return d.map(short).join(', ');
}

/** "IN, AE" typed by a person → ["IN", "AE"]; anything not two letters is dropped. */
export function parseCountries(text: string): string[] {
	return [
		...new Set(
			text
				.split(/[\s,]+/)
				.map((c) => c.trim().toUpperCase())
				.filter((c) => /^[A-Z]{2}$/.test(c))
		)
	];
}

/** One line about a rep's day: "50 a day · Mon to Fri · Asia/Kolkata · takes IN, AE". */
export function repLine(r: {
	day: { target: number; working_days: number[]; time_zone: string };
	takes: { countries: string[]; segments: string[]; list_ids: string[] };
}): string {
	const parts = [`${r.day.target} a day`, daysText(r.day.working_days), r.day.time_zone];
	if (r.takes.countries.length) parts.push(`takes ${r.takes.countries.join(', ')}`);
	if (r.takes.segments.length) parts.push(`segments ${r.takes.segments.join(', ')}`);
	if (r.takes.list_ids.length) parts.push(r.takes.list_ids.length === 1 ? '1 list' : `${r.takes.list_ids.length} lists`);
	return parts.join(' · ');
}
