import { dayMonth } from './round-lines';

/**
 * Small pure rules of the review page (Plan 4 fix round B): what the page decides in
 * code, kept out of the components so each one has a test.
 */

/** QA-7: a snapshot exists only when the studio comment says so; otherwise the page never asks for it (no 404). */
export function hasSnapshot(c: object): boolean {
	return 'has_snapshot' in c && c.has_snapshot === true;
}

/**
 * QA-6: how far to scroll the page so a marked point stays visible above a bottom sheet:
 * positive scrolls down. `pointY` and `sheetTop` are viewport pixels; the point keeps `margin`
 * above the sheet. A point already above it, or one with no position, needs no scroll.
 */
export function scrollToRevealPoint(pointY: number | null, sheetTop: number, margin = 24): number {
	if (pointY == null) return 0;
	const limit = sheetTop - margin;
	return pointY > limit ? Math.ceil(pointY - limit) : 0;
}

/** P-9: the recorded note as a detail line, in quotes; '' when there is none. */
export function noteDetail(note: string | null | undefined): string {
	const t = note?.trim();
	return t ? `“${t}”` : '';
}

/** P-14: refresh when the page comes back unless it just refreshed (focus and visibility both fire). */
export function shouldRefresh(lastMs: number, nowMs: number, minGapMs = 3000): boolean {
	return nowMs - lastMs >= minGapMs;
}

/** STUDIO-9: "Record their answer" leads somewhere only with something to record. */
export function recordAnswerOpen(n: { logged: number; checkable: number; approvable: number }): boolean {
	return n.logged > 0 || n.checkable > 0 || n.approvable > 0;
}
