/** Words of the Today page (design §7.1). */

/** "18 of 50 called today"; at the target, "50 of 50 called today. Target reached." */
export function headerLine(called: number, target: number): string {
	const line = `${called} of ${target} called today`;
	return called >= target ? `${line}. Target reached.` : line;
}

/** The banner when the sales lead looks at a rep's day: "You are viewing Asha's day". */
export function viewingLine(name: string): string {
	const first = name.trim().split(/\s+/)[0] || name;
	return `You are viewing ${first}'s day`;
}

type Listed = {
	sections: { total: number; items: { person_id: string }[] }[];
	target: number;
	called_today?: number;
};

/** The first person to call ("Start calling"), or null when the day is empty. */
export function firstPerson(today: Listed): string | null {
	for (const s of today.sections) if (s.items.length) return s.items[0].person_id;
	return null;
}

/** Fewer people listed (not yet called) plus already called today than the target: time to ask
 *  for fresh leads. The server counts the same way (review C2). */
export function isShort(today: Listed): boolean {
	const listed = today.sections.reduce((n, s) => n + s.total, 0);
	return listed + (today.called_today ?? 0) < today.target;
}

// ---- Today as one queue (sales redesign, Part 3) ----

const HEADINGS: Record<string, string> = {
	due: 'Late and due',
	timed: 'Call back at a set time',
	retry: 'Try again',
	fresh: 'Fresh'
};

/** The queue in call order: the sections that have somebody, each with the rep's own heading.
 *  A section with nobody is left out, so there are no empty boxes. `more` is how many people
 *  there are beyond the ones listed. */
export function queueSections<S extends { key: string; label: string; total: number; items: unknown[] }>(
	sections: S[]
): (S & { heading: string; more: number })[] {
	return sections
		.filter((s) => s.items.length > 0)
		.map((s) => ({ ...s, heading: HEADINGS[s.key] ?? s.label, more: Math.max(0, s.total - s.items.length) }));
}

/** "18 of 50 called". */
export function progressLine(called: number, target: number): string {
	return `${called} of ${target} called`;
}

/** How full the thin bar is, 0 to 100. */
export function progressPercent(called: number, target: number): number {
	if (target <= 0 || called <= 0) return 0;
	return Math.min(100, Math.round((called / target) * 100));
}

/** The Call button of a row (and "Start calling"): open the lead in the calling layout and dial
 *  it. */
export function callHref(personId: string): string {
	return `/sales/people/${personId}?call=1&queue=today`;
}

/** The lead page dials its main number when it was opened with `?call=1`. */
export function shouldAutoCall(params: { get(name: string): string | null }): boolean {
	return params.get('call') === '1';
}

/** A status by its name; empty while the names are not loaded (never the raw code). */
export function statusName(defs: { code: string; label: string }[], code: string): string {
	return defs.find((d) => d.code === code)?.label ?? '';
}

/** Minutes after midnight of "11:20 am", or null. */
export function clockMinutes(text: string): number | null {
	const m = /^(\d{1,2}):(\d{2})\s*(am|pm)$/i.exec(text.trim());
	if (!m) return null;
	return ((Number(m[1]) % 12) + (m[3].toLowerCase() === 'pm' ? 12 : 0)) * 60 + Number(m[2]);
}

/** Their time is worth a word only when it is not the rep's own (a minute apart is the same). */
export function showTheirTime(theirs: string, mine: string): boolean {
	const a = clockMinutes(theirs);
	const b = clockMinutes(mine);
	if (a === null) return false;
	if (b === null) return true;
	const gap = Math.abs(a - b);
	return Math.min(gap, 1440 - gap) > 1;
}

/** The last note as one line. */
export function lastNoteLine(note: string | null | undefined, max = 120): string {
	const line = (note ?? '').replace(/\s+/g, ' ').trim();
	return line.length > max ? `${line.slice(0, max - 1).trimEnd()}…` : line;
}

/** "2 of 5"; nothing until the limit is known and there has been a try. */
export function triesLine(tries: number, max: number | null | undefined): string {
	return tries > 0 && max ? `${tries} of ${max}` : '';
}

/** What a person called today was set to: "Call back, follow up Mon 14 Dec 10:30". */
export function doneLine(d: { status_label?: string | null; follow_up_on?: string | null; follow_up_time?: string | null }): string {
	if (!d.status_label) return '';
	if (!d.follow_up_on) return d.status_label;
	const [y, m, day] = d.follow_up_on.split('-').map(Number);
	const when = new Date(Date.UTC(y, m - 1, day, 12)).toLocaleDateString('en-GB', {
		weekday: 'short',
		day: 'numeric',
		month: 'short',
		timeZone: 'UTC'
	});
	return `${d.status_label}, follow up ${when}${d.follow_up_time ? ` ${d.follow_up_time.slice(0, 5)}` : ''}`;
}

/** The first person in the queue other than `current`: where Save and next goes after an outcome
 *  logged by hand (the server only says "next" for the wrap-up of a call). */
export function nextAfter(today: { sections: { items: { person_id: string }[] }[] }, current: string): string | null {
	for (const s of today.sections) for (const i of s.items) if (i.person_id !== current) return i.person_id;
	return null;
}
