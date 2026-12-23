/** What the outcome form shows and sends (design §8.2). Pure, so it runs in the unit tests;
 *  `OutcomeForm.svelte` draws it. */
import type { PendingWrapUp } from '../wrapup.svelte';
import type { SetStatusBody, WrapUpResult } from './types';

/** Which form the card shows: the one for an unanswered call, the one for a call that connected,
 *  or both with a toggle while the provider has not said yet. */
export type Form = 'no_answer' | 'connected' | 'either';

export function formFor(connected: boolean | undefined | null): Form {
	if (connected === true) return 'connected';
	if (connected === false) return 'no_answer';
	return 'either';
}

export interface Draft {
	/** The status chosen (connected) or the "Call back on…" choice (not connected). */
	status: SetStatusBody | null;
	remark: string;
}

/** The request body of `POST /api/sales/people/{id}/wrap-up`. */
export function bodyFor(
	pending: Pick<PendingWrapUp, 'callId' | 'source' | 'key'>,
	form: 'no_answer' | 'connected',
	draft: Draft,
	number?: string | null
) {
	const body: Record<string, unknown> = {
		source: pending.source,
		connected: form === 'connected'
	};
	if (pending.callId) body.call_id = pending.callId;
	if (pending.key) body.client_key = pending.key;
	if (number) body.number_e164 = number;
	if (draft.status) body.status = draft.status;
	// The note goes with either outcome (the one call card, CRM feedback 14 Dec).
	if (draft.remark.trim()) body.remark = draft.remark.trim();
	return body;
}

/** The toast after an outcome that closed the lead for having no mobile number (an untouched
 *  lead with only office lines, the owner's rule of 23 Dec). */
export const CLOSED_NO_MOBILE = 'No mobile number, so this lead is closed as No number found.';

/** That toast when the server says the save closed the lead (`closed_no_mobile`), else null. */
export function closedNoMobileText(res: { closed_no_mobile?: boolean } | null | undefined): string | null {
	return res?.closed_no_mobile ? CLOSED_NO_MOBILE : null;
}

/** "No answer · Sana Iqbal · attempt 3". */
export function noAnswerHeading(name: string, tries: number | null): string {
	return tries && tries > 0 ? `No answer · ${name} · attempt ${tries}` : `No answer · ${name}`;
}

/** The line after a no-answer save: when the person comes back to the list. */
export function comesBackText(
	res: Pick<WrapUpResult, 'next_try_at' | 'parked'> & { moving_on?: boolean },
	zone = 'Asia/Kolkata'
): string {
	if (res.parked && res.moving_on) return 'Tries used up. The lead goes to another rep, or to the sales manager if nobody is free.';
	if (res.parked) return 'Parked: too many tries. The sales manager decides what happens next.';
	if (!res.next_try_at) return '';
	const day = new Date(res.next_try_at).toLocaleDateString('en-GB', { weekday: 'long', timeZone: zone });
	return `Comes back to your list on ${day} morning.`;
}
