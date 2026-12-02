/** The server's agreement rules, as plain functions (no Svelte, no navigation): see `record.svelte.ts`. */
import { istToday } from '$lib/format';
import type { AgreementBody, Channel } from '$lib/project/types';

/** The most characters a note may have after trimming (`domain::on_behalf::MAX_AGREEMENT_NOTE`). */
export const MAX_NOTE = 300;
/** The counter shows from this many characters. */
export const NOTE_COUNTER_FROM = 250;

const CHANNEL_KEYS: readonly string[] = ['call', 'meeting', 'email', 'whatsapp', 'other'];

/** Today as `YYYY-MM-DD` in the studio's zone (IST), as the server's "not after today" reads it. */
export const todayLocal = istToday;

/** Characters as the server counts them (Unicode scalar values, not UTF-16 units). */
export function noteLength(note: string): number {
	return [...note.trim()].length;
}

export interface AgreementProblems {
	via?: string;
	agreed_on?: string;
	note?: string;
}

/**
 * The server's agreement rules (`domain::on_behalf::validate_agreement`), checked before
 * anything is sent: a known channel, a day not after today, a note of 1–300 characters after
 * trimming with no control characters except newline. Values are error codes. The earliest day
 * (the project's creation minus a year) is checked when it is known (`min`); the server checks it
 * either way.
 */
export function agreementProblems(
	a: { via: string; agreed_on: string; note: string },
	today: string,
	min?: string
): AgreementProblems {
	const out: AgreementProblems = {};
	if (!CHANNEL_KEYS.includes(a.via)) out.via = 'bad_channel';
	if (!/^\d{4}-\d{2}-\d{2}$/.test(a.agreed_on)) out.agreed_on = 'invalid_date';
	else if (a.agreed_on > today) out.agreed_on = 'agreed_in_future';
	else if (min && a.agreed_on < min) out.agreed_on = 'agreed_before_project';
	const note = a.note.trim();
	if (!note) out.note = 'agreement_note_required';
	else if (noteLength(note) > MAX_NOTE) out.note = 'agreement_note_too_long';
	// Control characters except tab, newline and carriage return (the server turns a pasted
	// carriage return into a newline: FUZZ-4).
	// eslint-disable-next-line no-control-regex
	else if (/[\u0000-\u0008\u000B\u000C\u000E-\u001F\u007F-\u009F]/.test(note)) out.note = 'agreement_bad_characters';
	return out;
}

/** The agreement to send, once `agreementProblems` is empty. */
export function agreementBody(a: { via: string; agreed_on: string; note: string }): AgreementBody {
	return { via: a.via as Channel, agreed_on: a.agreed_on, note: a.note.trim() };
}
