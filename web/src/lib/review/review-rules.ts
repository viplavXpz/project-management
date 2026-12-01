/**
 * Small pure rules of the review page (Plan 4 fix round B): what the page decides in
 * code, kept out of the components so each one has a test.
 */

/** QA-7: a snapshot exists only when the studio comment says so; otherwise the page never asks for it (no 404). */
export function hasSnapshot(c: object): boolean {
	return 'has_snapshot' in c && c.has_snapshot === true;
}

/** P-15: on a touch device one placed mark ends mark mode (a tap should not keep marking); a mouse keeps it. */
export function markModeAfterSave<M extends string>(mode: M | 'off', coarsePointer: boolean): M | 'off' {
	return coarsePointer ? 'off' : mode;
}

/** P-15: Escape leaves mark mode, unless something else is open (the composer or a dialog handles its own Escape). */
export function leavesMarkMode(key: string, mode: string, busyElsewhere: boolean): boolean {
	return key === 'Escape' && mode !== 'off' && !busyElsewhere;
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

/**
 * P-11: what the Approve dialog says beyond "this completes the review": approving confirms the
 * changes the client has not checked yet, and approving the final review is the delivery sign-off.
 */
export function approveNotes(addressedTotal: number, checkedCount: number): string[] {
	const unchecked = Math.max(0, addressedTotal - checkedCount);
	const notes: string[] = [];
	if (unchecked > 0) {
		notes.push(
			`Approving also confirms the ${unchecked === 1 ? '1 change' : `${unchecked} changes`} you have not checked yet.`
		);
	}
	notes.push('If this is the final review, approving it is your sign-off for delivery.');
	return notes;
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
