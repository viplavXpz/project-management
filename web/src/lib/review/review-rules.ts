import { dayMonth } from './round-lines';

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
export function approveNotes(addressedTotal: number, checkedCount: number, unaddressedSent = 0): string[] {
	const unchecked = Math.max(0, addressedTotal - checkedCount);
	const notes: string[] = [];
	if (unchecked > 0) {
		notes.push(
			`Approving also confirms the ${unchecked === 1 ? '1 change' : `${unchecked} changes`} you have not checked yet.`
		);
	}
	// CLIENT-9: comments already sent that the studio has not made stay unmade once approved.
	if (unaddressedSent > 0) {
		notes.push(
			unaddressedSent === 1
				? '1 comment you sent is not made yet. Approving accepts the version as it is: the studio will not make it.'
				: `${unaddressedSent} comments you sent are not made yet. Approving accepts the version as it is: the studio will not make them.`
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

/** CLIENT-2: who approved the version, as the client reading it is told (not recorded ones). */
export function approvedText(a: { on: string; by_you: boolean; by_name?: string | null }): string {
	if (a.by_you) return `You approved this on ${dayMonth(a.on)}.`;
	if (a.by_name) return `${a.by_name} approved this on ${dayMonth(a.on)}.`;
	return `Approved on ${dayMonth(a.on)}.`;
}

/** One sent comment of an earlier version the studio has not made yet. */
export interface CarriedOpenView {
	comment_id: string;
	number?: number | null;
	version_id: string;
	version_client_number?: number | null;
}

/** CLIENT-3: which changes "8 of 9 changes made" leaves out, and the version they were asked on. */
export function carriedText(carried: CarriedOpenView[]): string {
	if (carried.length === 0) return '';
	const parts = carried.map((c) => {
		const what = c.number ? `comment ${c.number}` : 'a comment';
		return c.version_client_number ? `${what} (Version ${c.version_client_number})` : what;
	});
	return `Not made yet: ${parts.join(', ')}.`;
}

/** STUDIO-9: "Record their answer" leads somewhere only with something to record. */
export function recordAnswerOpen(n: { logged: number; checkable: number; approvable: number }): boolean {
	return n.logged > 0 || n.checkable > 0 || n.approvable > 0;
}

/** STUDIO-9: what the record-approval dialog warns about before it is recorded. */
export function recordApprovalItems(clientStarted: boolean, logged: number): string[] {
	const items: string[] = [];
	if (clientStarted) items.push('The client has started this review in the portal; anything they have not sent will not be sent.');
	if (logged > 0) {
		items.push(
			logged === 1
				? '1 comment you logged for the client is not recorded yet: recording the approval leaves it unsent.'
				: `${logged} comments you logged for the client are not recorded yet: recording the approval leaves them unsent.`
		);
	}
	return items;
}
