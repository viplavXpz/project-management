/**
 * Virtualisation maths for the timeline (Plan 5 D12): which rows and days to render for a
 * scroll position. Rows have different heights (their lanes), so row positions are prefix sums.
 */

/** `offsets[i]` is where row `i` starts; `offsets[n]` is the total height. */
export function prefixOffsets(heights: readonly number[]): number[] {
	const out = [0];
	for (const h of heights) out.push(out[out.length - 1] + h);
	return out;
}

/** The first row whose bottom is below `y` (binary search). */
function rowAt(offsets: readonly number[], y: number): number {
	let lo = 0;
	let hi = offsets.length - 2;
	while (lo < hi) {
		const mid = (lo + hi) >> 1;
		if (offsets[mid + 1] <= y) lo = mid + 1;
		else hi = mid;
	}
	return lo;
}

/**
 * The rows to render: every row overlapping `[scrollTop, scrollTop + viewport)`, `overscan`
 * more on each side, and `keep` (the focused row) wherever it is. Ascending.
 */
export function visibleRows(
	offsets: readonly number[],
	scrollTop: number,
	viewport: number,
	overscan = 6,
	keep?: number | null
): number[] {
	const n = offsets.length - 1;
	if (n <= 0) return [];
	const first = rowAt(offsets, Math.max(0, scrollTop));
	let last = first;
	while (last + 1 < n && offsets[last + 1] < scrollTop + viewport) last++;
	const from = Math.max(0, first - overscan);
	const to = Math.min(n - 1, last + overscan);
	const out: number[] = [];
	for (let i = from; i <= to; i++) out.push(i);
	if (keep != null && keep >= 0 && keep < n && (keep < from || keep > to)) {
		out.push(keep);
		out.sort((a, b) => a - b);
	}
	return out;
}

/** The days (indexes from the timeline's first day) in view. */
export function visibleDays(
	scrollLeft: number,
	width: number,
	dayWidth: number,
	totalDays: number
): { first: number; last: number } {
	const first = Math.max(0, Math.floor(scrollLeft / dayWidth));
	const last = Math.min(totalDays - 1, Math.ceil((scrollLeft + width) / dayWidth) - 1);
	return { first, last: Math.max(first, last) };
}

/** The part of the day span `[start, end]` inside `[from, to]`, or `null`. */
export function clipToDays(
	start: number,
	end: number,
	from: number,
	to: number
): { from: number; to: number } | null {
	const a = Math.max(start, from);
	const b = Math.min(end, to);
	return a <= b ? { from: a, to: b } : null;
}

/** The most days one schedule window may cover (the API's limit). */
export const MAX_WINDOW_DAYS = 400;

/**
 * The window to fetch for the visible days `[first, last]` (day numbers): the visible range plus
 * one visible width on each side, the margins shrunk to stay within 400 days; a view wider than
 * 400 days gets its first 400.
 */
export function wantedWindow(first: number, last: number, maxDays = MAX_WINDOW_DAYS): { from: number; to: number } {
	const width = last - first + 1;
	if (width >= maxDays) return { from: first, to: first + maxDays - 1 };
	const margin = Math.min(width, Math.floor((maxDays - width) / 2));
	return { from: first - margin, to: last + margin };
}

/**
 * Whether the visible days have come within a quarter width of the fetched window's edge.
 * A window that is exactly what this view would fetch never needs another (no refetch loops).
 */
export function needsRefetch(
	fetched: { from: number; to: number } | null,
	first: number,
	last: number,
	maxDays = MAX_WINDOW_DAYS
): boolean {
	if (!fetched) return true;
	const wanted = wantedWindow(first, last, maxDays);
	if (wanted.from === fetched.from && wanted.to === fetched.to) return false;
	const quarter = Math.ceil((last - first + 1) / 4);
	return first - quarter < fetched.from || last + quarter > fetched.to;
}
