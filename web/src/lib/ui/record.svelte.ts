/**
 * Record a client decision made outside the portal (Plan 3B). `await recordDecision({...})` opens
 * the dialog; the dialog stays open while the caller's `submit` sends the agreement, and closes
 * only when it succeeds (or is refused as out of date: then the page itself says so). A refusal
 * that is the person's to fix (a bad date, a missing item) is shown inside the dialog, so what
 * they typed is never lost (P-10). One dialog serves the whole app (`RecordDecisionHost.svelte`
 * in the root layout).
 */
import { istToday } from '$lib/format';
import type { AgreementBody, Channel } from '$lib/project/types';
import { isStale, messageOf, type MutateResult } from './mutate.svelte';

/** How a `submit` ended: saved, or refused (`keepOpen`: the person fixes it in the dialog). */
export type RecordOutcome = { done: true } | { done: false; message: string; keepOpen: boolean };

export interface RecordRequest {
	title: string;
	/** What is being recorded ("The client confirms plan v2 with these dates:"). */
	summary: string;
	/** Optional list shown under the summary (for example the dates being confirmed). */
	items?: string[];
	confirmLabel: string;
	/** The earliest day they may have agreed (the project's creation day minus a year), when known. */
	min?: string;
	/** Sends the agreement. The dialog waits for it. */
	submit: (agreement: AgreementBody) => Promise<RecordOutcome>;
}

interface Pending extends RecordRequest {
	resolve: () => void;
}

export const recordState = $state<{ current: Pending | null }>({ current: null });

/** Opens the dialog; resolves once it has closed (saved, cancelled or refused as out of date). */
export function recordDecision(request: RecordRequest): Promise<void> {
	return new Promise((resolve) => {
		recordState.current?.resolve();
		recordState.current = { ...request, resolve };
	});
}

/**
 * The outcome of a `mutator.run` for the dialog. A stale refusal (the page reloaded) closes the
 * dialog, and the caller shows the message on the page; any other refusal keeps it open.
 */
export function outcomeOf(result: MutateResult): RecordOutcome {
	if (result.status === 'ok') return { done: true };
	const stale = result.status === 'error' && !!result.res && isStale(result.res.status, result.code);
	return { done: false, message: messageOf(result, { confirmed: true }), keepOpen: !stale };
}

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
	// Control characters except newline (a pasted carriage return included).
	// eslint-disable-next-line no-control-regex
	else if (/[\u0000-\u0009\u000B-\u001F\u007F-\u009F]/.test(note)) out.note = 'agreement_bad_characters';
	return out;
}

/** The agreement to send, once `agreementProblems` is empty. */
export function agreementBody(a: { via: string; agreed_on: string; note: string }): AgreementBody {
	return { via: a.via as Channel, agreed_on: a.agreed_on, note: a.note.trim() };
}
