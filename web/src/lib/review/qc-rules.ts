/**
 * QC by a colleague, the plain rules: which buttons a draft offers (one main button at a time, in
 * every state), the line that says where the check stands, and the words for what the server
 * refuses. The server decides; this only keeps the screens from offering what it would refuse.
 * No `$app` imports, so it is unit-tested in Node.
 */
import type { components } from '$lib/api/schema';
import { rowDay, instantDay } from '$lib/format';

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
}

export interface DraftButtons {
	/** The one orange button, or none. */
	main?: DraftButton;
	/** Quiet buttons, in the order to show them. */
	others: DraftButton[];
	/** The line under the state. */
	note: string;
}

export const isChecked = (qc: QcState | null) => qc === 'asked' || qc === 'passed' || qc === 'needs_work';

/** Who may press "Share with client" on this draft now, and with which words. */
function shareButton(i: DraftInput): DraftButton | null {
	// The version's own `may_share` decides when the server sent it; the role only words the button.
	const mine = i.mayShare ?? (i.role === 'lead' || i.shareBy === 'artist');
	if (!mine) return null;
	if (i.qc === 'passed') return { key: 'share', label: 'Share with client' };
	if (!i.qcRequired) return { key: 'share', label: i.qc === 'needs_work' ? 'Share anyway' : 'Share with client' };
	// QC is required and nobody passed it: only the Lead can go on, with a reason.
	return i.role === 'lead' ? { key: 'share_without', label: 'Share without QC…' } : null;
}

export function draftButtons(i: DraftInput): DraftButtons {
	if (i.shared === 'waiting') {
		return { others: i.mayUndo === false ? [] : [{ key: 'undo', label: 'Undo sharing' }], note: 'The message to the client goes out in a few minutes.' };
	}
	if (i.shared === 'sent') {
		return { others: [], note: 'From here only the Lead can take it back.' };
	}
	const share = shareButton(i);
	const others: DraftButton[] = [];
	let main: DraftButton | undefined;
	let note = '';
	const sharesFirst = i.role === 'lead' && i.shareBy === 'lead';
	switch (i.qc) {
		case 'asked':
			others.push({ key: 'withdraw', label: 'Withdraw' });
			if (share) others.push(share);
			note = 'You get a message when it is checked.';
			break;
		case 'needs_work':
			if (i.mayUpload) main = { key: 'upload', label: 'Upload new files' };
			else note = 'Only the artists on this draft can upload new files.';
			// New files do not end a "needs work" (only a pending or passed check ends): ask again when they are in.
			others.push({ key: 'ask', label: 'Send for QC again' });
			if (share) others.push(share);
			break;
		case 'passed':
			if (share && (i.role === 'lead') === (i.shareBy === 'lead')) main = share;
			else if (share) others.push(share);
			else note = "It is on the Lead's home to share. Nothing to do for you.";
			break;
		default: {
			const ask: DraftButton = { key: 'ask', label: 'Send for QC' };
			// A Lead who shares, where QC is not required, shares first; everyone else asks first.
			if (share && sharesFirst && share.key === 'share') {
				main = share;
				others.push(ask);
			} else {
				main = ask;
				if (share) others.push(share);
				else note = i.qcRequired ? 'This project needs QC before sharing.' : 'The Lead shares on this project.';
			}
		}
	}
	return { main, others, note };
}

// ---- Words --------------------------------------------------------------------------------

/** Where the check stands, one line. */
export function qcStatus(qc: QcView | null | undefined): { kind: 'dim' | 'warn' | 'ok'; text: string } {
	if (!qc || qc.state === 'withdrawn' || qc.state === 'reset') return { kind: 'dim', text: 'Not checked yet' };
	const who = first(qc.checker);
	if (qc.state === 'asked') return { kind: 'dim', text: `With ${who} for QC` };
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

/** Why the checker's box stopped taking an answer, while what they typed stays. */
export function endedNote(state: QcState): string {
	switch (state) {
		case 'withdrawn':
			return 'The request was taken back, so there is nothing to answer now. What you wrote is kept below.';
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
