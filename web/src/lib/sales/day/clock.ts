/**
 * Today's clock (review, 23 Dec 2026): which rows are held for their lead's calling hours changes
 * with the time, not only with a read of Today. A held row wakes when its `calls_from` passes; a
 * row being called crosses 19:00 in its lead's time and becomes held. Today looks again once a
 * minute, when the tab comes back (a laptop opened at 09:20, a tab brought to the front) and at
 * the next such moment; past one of them it reads Today again, so the server's hold is shown.
 */
import { isHeld, actionLabel, type At, type RowAction } from './today';

/** 19:00, the end of calling hours in the lead's time, in minutes. */
const HOURS_END = 19 * 60;

/** When the first callable row crosses 19:00 in its lead's time (an instant in ms), from its
 *  clock when Today was read (`local_time`, "18:40", at `readAt`); null when none will today. */
export function nextCrossing(rows: Iterable<RowAction & { local_time?: string | null; done?: boolean }>, readAt: number, at: At): number | null {
	let first: number | null = null;
	for (const r of rows) {
		if (r.done || isHeld(r, at) || actionLabel(r, at.day) !== 'Call') continue;
		const m = /^(\d{1,2}):(\d{2})$/.exec(r.local_time ?? '');
		if (!m) continue;
		const mins = Number(m[1]) * 60 + Number(m[2]);
		if (mins >= HOURS_END) continue;
		const when = readAt + (HOURS_END - mins) * 60_000;
		if (first === null || when < first) first = when;
	}
	return first;
}

/** The earlier of two moments (instants in ms or ISO strings); null when neither. */
export function earliest(a: number | string | null, b: number | string | null): number | null {
	const ms = (x: number | string | null) => (x === null ? null : typeof x === 'number' ? x : Date.parse(x));
	const [x, y] = [ms(a), ms(b)].map((v) => (v !== null && Number.isFinite(v) ? v : null));
	if (x === null) return y;
	if (y === null) return x;
	return Math.min(x, y);
}

export interface ClockPlaces {
	/** Where `focus` arrives (the window). */
	win: Pick<EventTarget, 'addEventListener' | 'removeEventListener'>;
	/** Where `visibilitychange` arrives (the document), and whether it is shown now. */
	doc: Pick<EventTarget, 'addEventListener' | 'removeEventListener'> & { visibilityState?: string };
}

/** Read again a moment after the moment itself (the server's clock may be a second behind). */
const SLACK_MS = 2_000;
const MINUTE_MS = 60_000;

/**
 * Call `tick(passed)` once a minute, when the tab is shown or focused again, and just after
 * `dueAt` (ms; null: none). `passed` says `dueAt` has gone by (Today should be read again).
 * Returns the way to stop.
 */
export function watchClock(tick: (passed: boolean) => void, dueAt: number | null, places?: ClockPlaces): () => void {
	const p = places ?? (typeof window === 'undefined' ? null : { win: window, doc: document });
	const fire = () => tick(dueAt !== null && Date.now() >= dueAt);
	const seen = () => {
		if (!p?.doc.visibilityState || p.doc.visibilityState === 'visible') fire();
	};
	const minute = setInterval(fire, MINUTE_MS);
	const due = dueAt === null ? null : setTimeout(fire, Math.min(2 ** 31 - 1, Math.max(0, dueAt - Date.now()) + SLACK_MS));
	p?.win.addEventListener('focus', fire);
	p?.doc.addEventListener('visibilitychange', seen);
	return () => {
		clearInterval(minute);
		if (due !== null) clearTimeout(due);
		p?.win.removeEventListener('focus', fire);
		p?.doc.removeEventListener('visibilitychange', seen);
	};
}
