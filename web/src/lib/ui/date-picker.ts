/** Pure day rules of `DatePicker`. Days are plain studio days, `YYYY-MM-DD`, never `Date` objects. */

/** Today plus seven days, or null when that day is outside `min`/`max`. */
export function plusWeek(today: string, min?: string, max?: string): string | null {
	const [y, m, d] = today.split('-').map(Number);
	const t = new Date(Date.UTC(y, m - 1, d + 7));
	const p = (n: number, w = 2) => String(n).padStart(w, '0');
	const day = `${p(t.getUTCFullYear(), 4)}-${p(t.getUTCMonth() + 1)}-${p(t.getUTCDate())}`;
	if ((min && day < min) || (max && day > max)) return null;
	return day;
}
