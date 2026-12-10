/** What the wrap-up card shows and sends (design §8.2). Pure, so it runs in the unit tests;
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

/** The words on the card's buttons, in order. */
export function buttonsFor(form: 'no_answer' | 'connected'): string[] {
	return form === 'no_answer'
		? ['Save and next', 'Call again', 'WhatsApp instead', 'Call back on…']
		: ['Book meeting', 'Send brochure', 'Later today', 'Save and next'];
}

/** The card's own state: open or shrunk to the pill, and whether a save is under way. */
export interface Card {
	expanded: boolean;
	saving: boolean;
}

export const OPEN_CARD: Card = { expanded: true, saving: false };

/** Escape shrinks the card to the pill; it never closes it (a call must be wrapped up). */
export function onEscape(card: Card): Card {
	return { ...card, expanded: false };
}

/** Whether a key shrinks the card: Escape pressed in the card itself. An Escape a date picker,
 *  menu or dialog has already used (`defaultPrevented`), or one pressed elsewhere on the page,
 *  leaves the card as it is. Shrinking keeps what the rep chose and typed. */
export function shrinksOn(e: { key: string; defaultPrevented: boolean }, inCard: boolean): boolean {
	return e.key === 'Escape' && !e.defaultPrevented && inCard;
}

/** Save is off while a save runs, and for a connected call until a status is chosen. */
export function saveDisabled(form: 'no_answer' | 'connected', card: Card, status: SetStatusBody | null): boolean {
	return card.saving || (form === 'connected' && !status);
}

export function pillText(count = 1): string {
	return count === 1 ? '1 call to wrap up' : `${count} calls to wrap up`;
}

export interface Draft {
	/** The status chosen (connected) or the "Call back on…" choice (not connected). */
	status: SetStatusBody | null;
	remark: string;
}

/** The request body of `POST /api/sales/people/{id}/wrap-up`. */
export function bodyFor(
	pending: Pick<PendingWrapUp, 'callId' | 'source'>,
	form: 'no_answer' | 'connected',
	draft: Draft,
	number?: string | null
) {
	const body: Record<string, unknown> = {
		source: pending.source,
		connected: form === 'connected'
	};
	if (pending.callId) body.call_id = pending.callId;
	if (number) body.number_e164 = number;
	if (draft.status) body.status = draft.status;
	if (form === 'connected' && draft.remark.trim()) body.remark = draft.remark.trim();
	return body;
}

/** Where to go after a save: the next person when there is one, else nowhere (the card closes). */
export function destination(res: Pick<WrapUpResult, 'next_person_id'>): string | null {
	return res.next_person_id ? `/sales/people/${res.next_person_id}` : null;
}

/** "No answer · Sana Iqbal · attempt 3". */
export function noAnswerHeading(name: string, tries: number | null): string {
	return tries && tries > 0 ? `No answer · ${name} · attempt ${tries}` : `No answer · ${name}`;
}

/** "Call ended · 2 min 14 s · Anita Rao" (the length only when known). */
export function connectedHeading(name: string, seconds: number | null): string {
	if (!seconds || seconds <= 0) return `Call ended · ${name}`;
	const m = Math.floor(seconds / 60);
	const s = seconds % 60;
	return `Call ended · ${m > 0 ? `${m} min ` : ''}${s} s · ${name}`;
}

/** The line after a no-answer save: when the person comes back to the list. */
export function comesBackText(
	res: Pick<WrapUpResult, 'next_try_at' | 'parked'> & { moving_on?: boolean },
	zone = 'Asia/Kolkata'
): string {
	if (res.parked && res.moving_on) return 'Tries used up. The lead goes to another rep, or to the sales lead if nobody is free.';
	if (res.parked) return 'Parked: too many tries. The sales lead decides what happens next.';
	if (!res.next_try_at) return '';
	const day = new Date(res.next_try_at).toLocaleDateString('en-GB', { weekday: 'long', timeZone: zone });
	return `Comes back to your list on ${day} morning.`;
}
