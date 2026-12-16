/** The words of "Find numbers and emails" (Apollo): the cost, the progress, the outcome. */

import { n } from './counts';

/** At most this many leads per press (the server says so too). */
export const FETCH_CAP = 500;

export interface FetchCost {
	need_email: number;
	need_phone: number;
	email_credits: number;
	phone_credits: number;
}

export interface FetchProgress {
	state: string;
	done: number;
	total: number;
}

export interface FetchResult {
	want_phone: boolean;
	emails_found: number;
	numbers_found: number;
	numbers_waiting: number;
	numbers_none: number;
}

const plural = (count: number, one: string, many: string) => `${n(count)} ${count === 1 ? one : many}`;

/** "12 leads have no email, 30 have no number. Up to 12 email credits and 240 phone credits (Apollo charges only for what it finds)." */
export function costSentence(c: FetchCost): string {
	const leads = c.need_email === 1 ? `${n(1)} lead has no email` : `${n(c.need_email)} leads have no email`;
	const phones = `${n(c.need_phone)} ${c.need_phone === 1 ? 'has' : 'have'} no number`;
	return (
		`${leads}, ${phones}. Up to ${plural(c.email_credits, 'email credit', 'email credits')} and ` +
		`${plural(c.phone_credits, 'phone credit', 'phone credits')} (Apollo charges only for what it finds).`
	);
}

/** "Finding numbers and emails… 30 of 42" */
export function progressLine(p: FetchProgress): string {
	return `Finding numbers and emails… ${n(p.done)} of ${n(p.total)}`;
}

/** Why a fetch stopped before the end. */
export function stopLine(reason: string | null | undefined): string {
	switch (reason) {
		case 'out_of_credits':
			return 'Apollo is out of credits.';
		case 'key_refused':
			return 'Check the Apollo key.';
		case 'not_set_up':
			return 'Apollo is not set up.';
		default:
			return 'The search stopped.';
	}
}

/** "3 emails found. 2 numbers found, 5 on their way, 1 not found." */
export function resultLine(r: FetchResult): string {
	const emails = `${plural(r.emails_found, 'email', 'emails')} found.`;
	if (!r.want_phone) return emails;
	return `${emails} ${plural(r.numbers_found, 'number', 'numbers')} found, ${n(r.numbers_waiting)} on their way, ${n(r.numbers_none)} not found.`;
}

/**
 * Why "Find both" is off: Apollo sends the numbers to this app's public address minutes later,
 * and this copy has none (a local or plain-http address), so numbers would be paid for and lost.
 */
export const PHONES_OFF =
	'Numbers can only be found on the live portal: Apollo sends them to its public address. Emails only works here.';

const REFUSALS: Record<string, string> = {
	apollo_not_set_up: 'Apollo is not set up.',
	too_many: `That is more than ${FETCH_CAP} leads. Select fewer and try again.`,
	nothing_to_find: 'These leads already have an email and a number, or are waiting for one.',
	apollo_webhook_unreachable: PHONES_OFF
};

/** A refusal code as a sentence. */
export function fetchRefusal(code: string | null | undefined): string {
	return (code && REFUSALS[code]) || 'Something went wrong. Try again.';
}

/** The lead's Details line while Apollo looks for a number. */
export function numberWaitLine(state: string | null | undefined): string {
	if (state === 'waiting') return 'Number on its way from Apollo';
	if (state === 'none') return 'Apollo found no number';
	return '';
}

/** `POST /api/sales/apollo/fetch/preview`: what a press would take and cost. */
export interface FetchPreview extends FetchCost {
	leads: number;
	skipped: number;
	taken: number;
	more: number;
	sentence: string;
	cap: number;
	too_many: boolean;
	/** False on a copy Apollo cannot reach (local, plain http): emails only. */
	phones_reachable: boolean;
}

/** A press and its progress. */
export interface FetchView extends FetchProgress, FetchResult {
	id: string;
	import_id: string | null;
	stop_reason: string | null;
	numbers_asked: number;
	created_at: string;
	finished_at: string | null;
}

/** Whose leads a press takes. */
export type FetchTarget = { import_id: string } | { person_ids: string[] };

/** "3 leads are left out: they came from a file, are marked do not contact, or need their Apollo list imported again." */
export function skippedLine(skipped: number): string {
	if (!skipped) return '';
	return skipped === 1
		? '1 lead is left out: it came from a file, is marked do not contact, or needs its Apollo list imported again.'
		: `${n(skipped)} leads are left out: they came from a file, are marked do not contact, or need their Apollo list imported again.`;
}

/** "The first 500 are taken now. Press again for the other 242." */
export function moreLine(more: number, cap = FETCH_CAP): string {
	return more > 0 ? `The first ${n(cap)} are taken now. Press again for the other ${n(more)}.` : '';
}
