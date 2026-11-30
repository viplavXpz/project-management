/**
 * Record a client decision made outside the portal (Plan 3B). `await recordDecision({...})`
 * resolves with how and when the client agreed (`AgreementBody`) when the person confirms, and
 * `null` when they cancel or press Escape: the same promise pattern as `confirmAction`. One
 * dialog serves the whole app (`RecordDecisionHost.svelte` in the root layout). The caller sends
 * the agreement with its own record route through `mutate()`.
 */
import type { AgreementBody, Channel } from '$lib/project/types';

export interface RecordRequest {
	title: string;
	/** What is being recorded ("The client confirms plan v2 with these dates:"). */
	summary: string;
	/** Optional list shown under the summary (for example the dates being confirmed). */
	items?: string[];
	confirmLabel: string;
}

interface Pending extends RecordRequest {
	resolve: (agreement: AgreementBody | null) => void;
}

export const recordState = $state<{ current: Pending | null }>({ current: null });

export function recordDecision(request: RecordRequest): Promise<AgreementBody | null> {
	return new Promise((resolve) => {
		recordState.current?.resolve(null);
		recordState.current = { ...request, resolve };
	});
}

/** The most characters a note may have after trimming (`domain::on_behalf::MAX_AGREEMENT_NOTE`). */
export const MAX_NOTE = 300;
/** The counter shows from this many characters. */
export const NOTE_COUNTER_FROM = 250;

const CHANNEL_KEYS: readonly string[] = ['call', 'meeting', 'email', 'whatsapp', 'other'];

/** Today as `YYYY-MM-DD` in the viewer's own time zone. */
export function todayLocal(now: Date = new Date()): string {
	const p = (n: number) => String(n).padStart(2, '0');
	return `${now.getFullYear()}-${p(now.getMonth() + 1)}-${p(now.getDate())}`;
}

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
 * (the project's creation) is the server's to check: `agreed_before_project`.
 */
export function agreementProblems(
	a: { via: string; agreed_on: string; note: string },
	today: string
): AgreementProblems {
	const out: AgreementProblems = {};
	if (!CHANNEL_KEYS.includes(a.via)) out.via = 'bad_channel';
	if (!/^\d{4}-\d{2}-\d{2}$/.test(a.agreed_on)) out.agreed_on = 'invalid_date';
	else if (a.agreed_on > today) out.agreed_on = 'agreed_in_future';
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
