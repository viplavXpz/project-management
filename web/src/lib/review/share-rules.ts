/**
 * Sharing, the plain rules: when a reason is asked, what the share dialog says, the countdown of a share
 * that waits, and the words for how a wait ended. The server decides; this only words it. Pure, tested in Node.
 */

const first = (name: string) => name.trim().split(/\s+/)[0] ?? name;

/** The wait the studio promises in the dialog (the server's default; the browser tests run with none). */
export const SHARE_WAIT_MINUTES = 5;

/** A reason is asked of whoever holds `version.share` when the project wants QC and nobody passed it. */
export function needsReason(i: { required: boolean; passed: boolean; holdsShare: boolean }): boolean {
	return i.required && !i.passed && i.holdsShare;
}

export function shareDialogLines(i: { name: string; company: string; checker: string | null; passed: boolean }) {
	const qc = i.passed && i.checker ? `QC passed by ${first(i.checker)}.` : 'Nobody has passed QC on it.';
	return {
		what: `${i.name} becomes a version for ${i.company}. ${qc}`,
		wait: `The message goes out in ${SHARE_WAIT_MINUTES} minutes. Until then you can undo this, and ${i.company} sees nothing.`
	};
}

/** The countdown of a share that waits, from the server's `due_at` and a clock corrected to the server's. */
export function countdownText(due: string, now: number): string {
	const ms = Date.parse(due) - now;
	if (!(ms > 0)) return 'The message to the client is going out now.';
	if (ms < 60_000) return 'The message to the client goes out in less than a minute.';
	const m = Math.ceil(ms / 60_000);
	return `The message to the client goes out in ${m === 1 ? '1 minute' : `${m} minutes`}.`;
}

/** M-5: the client is writing on the version they have. The Lead is asked first; an artist is sent to the Lead. */
export function clientDraftingSentence(holdsShare: boolean): string {
	return holdsShare
		? 'The client is still writing feedback on the version they have now.'
		: 'The client is still writing feedback on the version they have now. Ask the Lead, who can share it anyway.';
}

/** What happened when a share that waited is no longer waiting. */
export function endedWords(i: { wasWaiting: boolean; waiting: boolean; shared: boolean }): string {
	if (!i.wasWaiting || i.waiting) return '';
	return i.shared
		? 'It went to the client.'
		: 'The share did not go out, and the client saw nothing. The reason is in your notifications.';
}

/** The refusals of Undo sharing, in words. */
export const UNDO_MESSAGES: Record<string, string> = {
	already_shared: 'It reached the client already. From here only the Lead can take it back.',
	project_archived: 'This project is archived.'
};

/** The refusals of Share with client that this screen words itself. */
export const SHARE_MESSAGES: Record<string, string> = {
	share_pending: 'Another version of this milestone goes out in a few minutes. Undo that one first.',
	qc_required: 'This project needs QC before sharing. Ask a colleague to check it first.',
	already_shared: 'This version is already shared with the client.',
	not_allowed: 'You cannot share this version. Ask the Lead.'
};
