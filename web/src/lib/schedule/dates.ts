/**
 * Date maths for the schedule (Plan 5 D9). Every date is an IST calendar day written
 * `YYYY-MM-DD`; it is turned into a whole UTC day number and back, so nothing depends on the
 * browser's time zone. "Today" always comes from the API (`ScheduleView.today`), never from the
 * browser's clock.
 */

const MS_PER_DAY = 86_400_000;
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const MONTHS_LONG = [
	'January',
	'February',
	'March',
	'April',
	'May',
	'June',
	'July',
	'August',
	'September',
	'October',
	'November',
	'December'
];
const WEEKDAYS = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];

function parts(day: string): [number, number, number] {
	const [y, m, d] = day.split('-').map(Number);
	return [y, m, d];
}

/** Whole days since 1970-01-01. */
export function dayNumber(day: string): number {
	const [y, m, d] = parts(day);
	return Math.round(Date.UTC(y, m - 1, d) / MS_PER_DAY);
}

/** The `YYYY-MM-DD` of a day number. */
export function dayFromNumber(n: number): string {
	const date = new Date(n * MS_PER_DAY);
	const p = (v: number) => String(v).padStart(2, '0');
	return `${date.getUTCFullYear()}-${p(date.getUTCMonth() + 1)}-${p(date.getUTCDate())}`;
}

export function addDays(day: string, days: number): string {
	return dayFromNumber(dayNumber(day) + days);
}

/** `b - a` in days. */
export function daysBetween(a: string, b: string): number {
	return dayNumber(b) - dayNumber(a);
}

/** ISO weekday: 1 = Monday ... 7 = Sunday. */
export function isoWeekday(day: string): number {
	// 1970-01-01 was a Thursday (4).
	return ((((dayNumber(day) + 3) % 7) + 7) % 7) + 1;
}

/** The Monday of the day's week (weeks run Monday to Sunday). */
export function weekStart(day: string): string {
	return addDays(day, 1 - isoWeekday(day));
}

export function monthStart(day: string): string {
	return `${day.slice(0, 7)}-01`;
}

/** "3 Dec". */
export function formatDay(day: string): string {
	const [, m, d] = parts(day);
	return `${d} ${MONTHS[m - 1]}`;
}

/** "Mon 3 Dec". */
export function formatDayWithWeekday(day: string): string {
	return `${WEEKDAYS[isoWeekday(day) - 1]} ${formatDay(day)}`;
}

/** "3–7 Dec", "30 Nov – 2 Dec", or "3 Dec" for one day (years are left out). */
export function formatRange(start: string, end: string): string {
	if (start === end) return formatDay(start);
	const [, ms, ds] = parts(start);
	const [, me, de] = parts(end);
	if (ms === me && start.slice(0, 4) === end.slice(0, 4)) return `${ds}–${de} ${MONTHS[me - 1]}`;
	return `${formatDay(start)} – ${formatDay(end)}`;
}

/** "3 December" (for accessible names). */
export function longDay(day: string): string {
	const [, m, d] = parts(day);
	return `${d} ${MONTHS_LONG[m - 1]}`;
}

/** "3 to 7 December", "30 November to 2 December" (for accessible names). */
export function rangeLabel(start: string, end: string): string {
	if (start === end) return longDay(start);
	const [, ms, ds] = parts(start);
	const [, me] = parts(end);
	if (ms === me && start.slice(0, 4) === end.slice(0, 4)) return `${ds} to ${longDay(end)}`;
	return `${longDay(start)} to ${longDay(end)}`;
}

/** Month heading: "December 2026". */
export function monthLabel(day: string): string {
	const [y, m] = parts(day);
	return `${MONTHS_LONG[m - 1]} ${y}`;
}

export function shortWeekday(day: string): string {
	return WEEKDAYS[isoWeekday(day) - 1];
}

/** Whether `day` is a working day: its ISO weekday is in `weekdays` and it is no holiday. */
export function isWorking(day: string, weekdays: readonly number[], holidays: ReadonlySet<string> | readonly string[]): boolean {
	const off = holidays instanceof Set ? holidays.has(day) : (holidays as readonly string[]).includes(day);
	return weekdays.includes(isoWeekday(day)) && !off;
}

/** Working days from `start` to `end`, both included. */
export function workingDays(
	start: string,
	end: string,
	weekdays: readonly number[],
	holidays: readonly string[]
): number {
	const off = new Set(holidays);
	let n = 0;
	for (let d = dayNumber(start), last = dayNumber(end); d <= last; d++) {
		if (isWorking(dayFromNumber(d), weekdays, off)) n++;
	}
	return n;
}
