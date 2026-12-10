/**
 * QC by a colleague, the plain rules: which buttons a draft offers (one main button at a time, in
 * every state), the line that says where the check stands, and the words for what the server
 * refuses. The server decides; this only keeps the screens from offering what it would refuse.
 * No `$app` imports, so it is unit-tested in Node.
 */
import type { components } from '$lib/api/schema';
import { instantDay, istTime, istToday, rowDay } from '$lib/format';

export type QcView = components['schemas']['QcView'];
export type QcState = components['schemas']['QcState'];

const first = (name: string) => name.trim().split(/\s+/)[0] ?? name;

export type DraftKey = 'ask' | 'withdraw' | 'share' | 'share_without' | 'upload' | 'undo';

export interface DraftButton {
	key: DraftKey;
	label: string;
}

export interface DraftInput {
	/** The request's state; `null`, `withdrawn` and `reset` all mean: not checked yet. */
	qc: QcState | null;
	/** The project wants QC before sharing. */
	qcRequired: boolean;
	/** Who shares review versions: the artists, or whoever holds `version.share`. */
	shareBy: 'artist' | 'lead';
	/** `lead`: holds `version.share`. `artist`: may only upload. */
	role: 'artist' | 'lead';
	mayUpload: boolean;
	/** Where the share stands: not yet, waiting for its time (it can be undone), or gone to the client. */
	shared: 'no' | 'waiting' | 'sent';
	/** The version says the caller may share it (`may_share`); default true. */
	mayShare?: boolean;
	/** Waiting: the caller pressed it, or holds `version.share`. Default true. */
	mayUndo?: boolean;
	/** The version says the caller may send it for QC and withdraw that (`may_ask_qc`); default true. */
	mayAsk?: boolean;
	/** The version belongs to an internal milestone: it is never shared. */
	internal?: boolean;
	/** The client had it once (it was taken back): only whoever holds `version.share` shares it again. */
	everShared?: boolean;
	/** The caller asked for the check: the answer comes to them. */
	askedByMe?: boolean;
}

export interface DraftButtons {
	/** The one orange button, or none. */
	main?: DraftButton;
	/** Quiet buttons, in the order to show them. */
	others: DraftButton[];
	/** The line under the state. */
	note: string;
}

/** Who may press "Share with client" on this draft now, and with which words. */
function shareButton(i: DraftInput): DraftButton | null {
	if (i.internal) return null;
	// The version's own `may_share` decides when the server sent it; the role only words the button.
	const mine = i.mayShare ?? (i.role === 'lead' || i.shareBy === 'artist');
	if (!mine) return null;
	if (i.qc === 'passed') return { key: 'share', label: 'Share with client' };
	if (!i.qcRequired) return { key: 'share', label: i.qc === 'needs_work' ? 'Share anyway' : 'Share with client' };
	// QC is required and nobody passed it: only the Lead Artist can go on, with a reason.
	return i.role === 'lead' ? { key: 'share_without', label: 'Share without QC…' } : null;
}

/** Whose turn it is, for somebody who may not share. */
function whoShares(i: DraftInput): string {
	if (i.internal) return 'This step is internal: the client never gets it.';
	if (i.everShared && i.shareBy === 'artist') return 'Only the Lead Artist can share it again.';
	if (i.qcRequired && i.qc !== 'passed') return 'This project needs QC before sharing.';
	if (i.shareBy === 'artist') return 'Someone else on this project shares it. If nobody can, ask the Lead Artist.';
	return i.qc === 'passed' ? "It is on the Lead Artist's home to share. Nothing to do for you." : 'The Lead Artist shares on this project.';
}

export function draftButtons(i: DraftInput): DraftButtons {
	if (i.shared === 'waiting') {
		return { others: i.mayUndo === false ? [] : [{ key: 'undo', label: 'Undo sharing' }], note: 'The message to the client goes out in a few minutes.' };
	}
	if (i.shared === 'sent') {
		return { others: [], note: 'From here only the Lead Artist can take it back.' };
	}
	const share = shareButton(i);
	const mayAsk = i.mayAsk !== false;
	const others: DraftButton[] = [];
	let main: DraftButton | undefined;
	let note = '';
	switch (i.qc) {
		case 'asked':
			if (mayAsk) others.push({ key: 'withdraw', label: 'Withdraw' });
			if (share && mayAsk) others.push(share);
			else if (share) main = share;
			note = i.askedByMe ? 'You get a message when it is checked.' : '';
			if (!main && others.length === 0 && !note) note = 'Nothing to do for you until it is checked.';
			break;
		case 'needs_work':
			// New files start the check over: the draft is "not checked yet" again, with Send for QC.
			if (i.mayUpload) {
				main = { key: 'upload', label: 'Upload new files' };
				if (share) others.push(share);
			} else {
				main = share ?? undefined;
				note = 'Only the artists on this draft can upload new files.';
			}
			break;
		case 'passed':
			main = share ?? undefined;
			if (!share) note = whoShares(i);
			break;
		default: {
			const ask: DraftButton = { key: 'ask', label: 'Send for QC' };
			// A Lead Artist who shares, where QC is not required, shares first; everyone else asks first.
			if (share && (!mayAsk || (i.role === 'lead' && i.shareBy === 'lead' && share.key === 'share'))) {
				main = share;
				if (mayAsk) others.push(ask);
			} else {
				if (mayAsk) main = ask;
				if (share) others.push(share);
				else note = whoShares(i);
			}
		}
	}
	return { main, others, note };
}

/** Held words keep the box whoever is asked now: they are the viewer's own.
 *  The checker's box (`box`) and whether it takes an answer (`answering`: then it is the room's bar). */
export function checkingNow(qc: Pick<QcView, 'state' | 'checker_is_me'> | null | undefined, holding: boolean): { box: boolean; answering: boolean } {
	const answering = !!qc?.checker_is_me && qc.state === 'asked';
	return { box: answering || holding, answering };
}

// ---- Words --------------------------------------------------------------------------------

/** The checker's first name; somebody who may not see names reads "a colleague" (the server says "Studio"). */
export const checkerWord = (name: string) => (name === 'Studio' ? 'a colleague' : first(name));

/** What the toast says after Withdraw. */
export const WITHDRAWN = 'Withdrawn';

/** Where the check stands, one line. The time is the studio's. */
export function qcStatus(qc: QcView | null | undefined, today: string = istToday()): { kind: 'dim' | 'warn' | 'ok'; text: string } {
	if (!qc || qc.state === 'withdrawn' || qc.state === 'reset') return { kind: 'dim', text: 'Not checked yet' };
	const who = checkerWord(qc.checker);
	if (qc.state === 'asked') {
		const on = qc.asked_at ? instantDay(qc.asked_at) : '';
		const since = !on ? '' : ` since ${on === today ? istTime(qc.asked_at) : rowDay(on, today)}`;
		return { kind: 'dim', text: `With ${who} for QC${since}` };
	}
	if (qc.state === 'needs_work') return { kind: 'warn', text: `Needs work, says ${who}` };
	const day = qc.answered_at ? rowDay(instantDay(qc.answered_at)) : '';
	return { kind: 'ok', text: `QC passed by ${who}${day ? `, ${day}` : ''}` };
}

export const QC_MESSAGES: Record<string, string> = {
	qc_open: 'This draft is already with a colleague for QC.',
	own_work: 'You cannot check your own work. Choose someone else.',
	not_available: 'This person cannot check right now. Choose someone else.',
	look_at_too_long: 'Keep "What to look at" under 300 characters.',
	invalid_look_at: 'Write "What to look at" in plain sentences.',
	empty_version: 'This draft has no files yet.',
	files_not_ready: 'Some files are still being prepared. Try again in a moment.',
	version_frozen: 'The client has seen this version, so it cannot be checked.',
	project_archived: 'This project is archived.',
	comment_needed: 'Write what needs work first, then press Needs work.',
	qc_changed: 'This check changed while you were looking. What you wrote is still here.'
};

/** What "Needs work" says when no comment of the checker's stands on the draft. */
export const NEEDS_COMMENT = 'Write what needs work first, then press Needs work.';

/** Whether the request shown is the one this person had open (`answering`: its id, '' after a reload). */
export const sameCheck = (qc: Pick<QcView, 'id' | 'checker_is_me'>, answering: string) =>
	qc.checker_is_me && (!answering || answering === qc.id);

/** `same`: the request the checker had open (after a withdrawal the server may name an older one).
 *  Why the checker's box stopped taking an answer, while what they typed stays. */
export function endedNote(state: QcState, same = true): string {
	if (!same) return 'This check ended. What you wrote is kept below.';
	switch (state) {
		case 'withdrawn':
			return 'This check was withdrawn, so there is nothing to answer now. What you wrote is kept below.';
		case 'reset':
			return 'The files changed, so this check ended. What you wrote is kept below.';
		case 'passed':
		case 'needs_work':
			return 'This check was already answered. What you wrote is kept below.';
		default:
			return '';
	}
}

/** What the checker had open: the version, and the words typed and not sent. */
export interface QcWatch {
	version: string;
	text: string;
	/** Whose words: another person signing in on this tab never sees them. */
	user: string;
}

export const ROOM_ENDED = 'This check ended. Your text is still here, copy it if you need it.';

/**
 * The room answered 404 while a check was open (the access of a checker from outside the project ends
 * with the request): `keep` the words on screen, `leave` for My work, or nothing special (`plain`).
 */
export function whenRoomGone(watch: QcWatch | null, path: string, user: string): 'keep' | 'leave' | 'plain' {
	if (!watch || watch.user !== user || !path.includes(`/versions/${watch.version}`)) return 'plain';
	return watch.text.trim() ? 'keep' : 'leave';
}
