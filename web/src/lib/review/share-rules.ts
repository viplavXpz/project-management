/**
 * Sharing, the plain rules: when a reason is asked, what the share dialog says, the countdown of a share
 * that waits, and the words for how a wait ended. The server decides; this only words it. Pure, tested in Node.
 */

import { IST_DEADLINE, rowDay } from '$lib/format';
import { checkerWord } from './qc-rules';

/** A reason is asked of whoever holds `version.share` when the project wants QC and nobody passed it. */
export function needsReason(i: { required: boolean; passed: boolean; holdsShare: boolean }): boolean {
	return i.required && !i.passed && i.holdsShare;
}

/** The dialog's three lines. The wait and the client's day come from the server (`share-check`). */
export function shareDialogLines(i: {
	name: string;
	company: string;
	checker: string | null;
	passed: boolean;
	holdSeconds: number;
	dueOn: string;
	/** The number the client will read, from the server. */
	nextNumber: number | null;
	/** Nobody at the client can sign in: no deadline beside that warning, and no message goes out. */
	nobodyIn?: boolean;
}) {
	const qc = i.passed && i.checker ? `QC passed by ${checkerWord(i.checker)}.` : 'Nobody has passed QC on it.';
	const minutes = Math.ceil(i.holdSeconds / 60);
	return {
		what: `${i.name} becomes ${i.nextNumber ? `Version ${i.nextNumber}` : 'a version'} for ${i.company}. ${qc}`,
		deadline: i.dueOn && !i.nobodyIn ? `${i.company} has until ${rowDay(i.dueOn)}, ${IST_DEADLINE} to answer.` : '',
		wait:
			minutes > 0
				? `The message goes out in ${minutes === 1 ? '1 minute' : `${minutes} minutes`}. Until then you can undo this, and ${i.company} sees nothing.`
				: 'The message goes out right away.'
	};
}

/** After the client has it: until when they answer, and who can still take it back. */
export function answersBy(company: string, dueOn: string | null | undefined): string {
	const by = dueOn ? `${company} answers by ${rowDay(dueOn)}, ${IST_DEADLINE}. ` : '';
	return `${by}From here only the Lead Artist can take it back.`;
}

/**
 * The countdown of a share that waits, from the server's `due_at` and a clock corrected to the server's
 * (never the browser's own). "You can undo" only to whoever pressed it
 * (`mine`). Nothing is called shared before it reached the client.
 */
export function goingText(due: string, now: number, company: string, mine: boolean): string {
	const undo = mine ? ' You can undo until then.' : '';
	const ms = Date.parse(due) - now;
	if (!(ms > 0)) return `Going to ${company} now.`;
	if (ms < 60_000) return `Going to ${company} in less than a minute.${undo}`;
	// The clocks may differ by a moment: 5 minutes and a second are still 5 minutes.
	const m = Math.ceil((ms - 5_000) / 60_000);
	return `Going to ${company} in ${m === 1 ? '1 minute' : `${m} minutes`}.${undo}`;
}

/**
 * The server's clock is read from a response header that counts whole seconds, so the corrected clock can
 * be up to a second or so behind it.
 */
const CLOCK_SLACK_MS = 2_000;

/** Is this share still waiting to go out? A due time within the clock's own error has arrived. */
export function stillGoing(due: string, now: number): boolean {
	return Date.parse(due) - now > CLOCK_SLACK_MS;
}

/** "Share without QC" is for the Lead Artist; the Lead Artist who gets this refusal is told what to do, not sent round. */
export function qcRequiredMessage(holdsShare: boolean): string {
	return holdsShare
		? 'Nobody has passed QC on this now. Press Share without QC and write a reason, or send it for QC.'
		: 'This project needs QC before sharing. Ask a colleague to check it first.';
}

/** M-5: the client is writing on the version they have. The Lead Artist is asked first; an artist is sent to the Lead Artist. */
export function clientDraftingSentence(holdsShare: boolean): string {
	return holdsShare
		? 'The client is still writing feedback on the version they have now.'
		: 'The client is still writing feedback on the version they have now. Ask the Lead Artist, who can share it anyway.';
}

export const WENT = 'It went to the client.';
/** The line stays until the next press, but never after the version was taken back. */
export const stillTrue = (said: string, shared: boolean) => (said === WENT && !shared ? '' : said);

/** What happened when a share that waited is no longer waiting. */
export function endedWords(i: { wasWaiting: boolean; waiting: boolean; shared: boolean; due: string; now: number; /** The caller pressed Share: the reason went to them. */ mine: boolean }): string {
	if (!i.wasWaiting || i.waiting) return '';
	if (i.shared) return WENT;
	// Gone before its time: somebody undid it. Only after its time did it fail by itself.
	if (Date.parse(i.due) > i.now) return 'It was undone. The client saw nothing.';
	return `The share did not go out, and the client saw nothing.${i.mine ? ' The reason is in your notifications.' : ''}`;
}

/** One line after a setting was saved: what changes now. */
export function settingsNote(before: { who: 'artist' | 'lead'; req: boolean }, after: { who: 'artist' | 'lead'; req: boolean }): string {
	const out: string[] = [];
	if (before.who !== after.who)
		out.push(
			after.who === 'lead'
				? 'Artists can no longer share on this project. New versions wait for the Lead Artist.'
				: 'Artists can share their own versions again.'
		);
	if (before.req !== after.req)
		out.push(
			after.req
				? 'Drafts need QC before they can be shared. Shares that are waiting are checked again at the end.'
				: 'Sharing no longer waits for QC.'
		);
	return out.join(' ');
}

/** The refusals of Undo sharing, in words. */
export const UNDO_MESSAGES: Record<string, string> = {
	already_shared: 'It reached the client already. From here only the Lead Artist can take it back.',
	project_archived: 'This project is archived.'
};

/** The refusals of Share with client that this screen words itself. */
export const SHARE_MESSAGES: Record<string, string> = {
	share_pending: 'Another version of this milestone goes out in a few minutes. Undo that one first.',
	already_shared: 'This version is already shared with the client.',
	not_allowed: 'You cannot share this version. Ask the Lead Artist.'
};
