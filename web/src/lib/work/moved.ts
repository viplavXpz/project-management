/**
 * "Dates moved": the API gives My work no history of a card's dates, so this browser remembers
 * the dates it last showed for each item. When they differ the card says "Moved from 8 to 11 Dec"
 * for three days. It works from the second visit on this browser; a new browser starts clean.
 * (A server field would be better: `moved_from` on the work item. Not needed to ship this.)
 */
import { formatRange } from '$lib/schedule/dates';

export const MOVED_DAYS = 3;
const DAY_MS = 24 * 60 * 60 * 1000;

export interface Span {
	start: string;
	end: string;
}
export interface Seen extends Span {
	moved?: { start: string; end: string; at: number };
}

/** What to remember after showing `now`'s dates, given what was remembered before. */
export function reconcile(prev: Seen | undefined, cur: Span, at: number): Seen {
	if (!prev) return { start: cur.start, end: cur.end };
	if (prev.start === cur.start && prev.end === cur.end) return prev;
	return { start: cur.start, end: cur.end, moved: { start: prev.start, end: prev.end, at } };
}

/** "Moved from 8 to 11 Dec" while it is recent, else null. */
export function movedLabel(seen: Seen | undefined, at: number): string | null {
	const m = seen?.moved;
	if (!m || at - m.at > MOVED_DAYS * DAY_MS) return null;
	return `Moved from ${formatRange(m.start, m.end)}`;
}

const KEY = 'xp.work.seen';

export function loadSeen(): Record<string, Seen> {
	try {
		const raw = localStorage.getItem(KEY);
		const parsed = raw ? (JSON.parse(raw) as unknown) : {};
		return parsed && typeof parsed === 'object' ? (parsed as Record<string, Seen>) : {};
	} catch {
		return {};
	}
}

export function saveSeen(seen: Record<string, Seen>) {
	try {
		localStorage.setItem(KEY, JSON.stringify(seen));
	} catch {
		// Storage blocked: the card just does not mention moves.
	}
}
