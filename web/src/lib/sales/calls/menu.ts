/**
 * The Call entry of a phone-number menu (lane C; the foundation's signature).
 *
 * - "Call" when calling is set up for the rep, the number's country is switched on and the
 *   screen is not a phone's: the server starts the call and Exotel rings the rep's phone tab.
 *   Disabled, with the reason, while the phone is offline, a call is in hand or another
 *   person's wrap-up waits.
 * - "Call from my phone" otherwise: it opens the phone's dialler and then the wrap-up card, so
 *   the call is still logged (design §7.2, §8.7). Disabled too while a browser call is in hand.
 *
 * A call starts only from the item (or Enter on it), never from a row click.
 */
import type { MenuItem, PersonRef, PhoneRef } from '../types';
import { wrapUp } from '../wrapup.svelte';
import { countryEnabled, phone as phoneState } from './phone.svelte';

export const WRAP_UP_FIRST = 'Wrap up the last call first';

/** What stops any call to this number: do not contact, a bad number, another person's wrap-up. */
function blockedReason(person: PersonRef, phone: PhoneRef): string | undefined {
	const pending = wrapUp.pending;
	if (person.do_not_contact) return 'Marked do not contact';
	if (!phone.valid) return 'Not a number we can call';
	if (pending !== null && pending.personId !== person.id) return WRAP_UP_FIRST;
	return undefined;
}

/** Another person's call still waits for its outcome: the way to that lead, so "Wrap up the last
 *  call first" is never a dead end. */
export function waitingElsewhere(person: PersonRef): MenuItem['go'] {
	const pending = wrapUp.pending;
	if (pending === null || pending.personId === person.id || person.do_not_contact) return undefined;
	return { href: `/sales/people/${pending.personId}`, label: pending.name ? `Open ${pending.name}` : 'Open that lead' };
}

/** Whether browser calling takes this number (set up, a wide screen, its country switched on). */
function inBrowser(phone: PhoneRef): boolean {
	const s = phoneState.state;
	return s.calling && !s.narrow && countryEnabled(phone.e164, s.countries);
}

/** "Call from my phone": the phone's dialler, then the outcome, so the call is still logged.
 *  Not offered while a browser call is in hand (the phone tab's, or this one's). */
export function fromMyPhone(person: PersonRef, phone: PhoneRef): MenuItem {
	const blocked = blockedReason(person, phone);
	const reason = blocked ?? (phoneState.state.busy ? 'You are on a call' : undefined);
	return {
		label: 'Call from my phone',
		disabled: reason !== undefined,
		reason,
		go: blocked === WRAP_UP_FIRST ? waitingElsewhere(person) : undefined,
		run: () => {
			if (reason) return;
			window.location.href = `tel:${phone.e164}`;
			wrapUp.open({ personId: person.id, source: 'phone', name: person.name, key: crypto.randomUUID() });
		}
	};
}

/** The browser phone is offline and nothing else stops the call: the lead page's Call says so,
 *  with Reconnect and Call from my phone, instead of doing nothing (spec Part 4). */
export function offlineChoice(person: PersonRef, phone: PhoneRef): boolean {
	const s = phoneState.state;
	return inBrowser(phone) && s.dock === 'offline' && !s.busy && blockedReason(person, phone) === undefined;
}

export function callItem(person: PersonRef, phone: PhoneRef): MenuItem {
	const s = phoneState.state;
	if (!inBrowser(phone)) return fromMyPhone(person, phone);
	const blocked = blockedReason(person, phone);
	const reason = blocked ?? (s.busy ? 'You are on a call' : s.dock === 'offline' ? 'Your phone is offline' : undefined);
	return {
		label: 'Call',
		go: blocked === WRAP_UP_FIRST ? waitingElsewhere(person) : undefined,
		hint: reason ? undefined : s.dock === 'other_tab' ? 'Rings in your phone tab' : 'Enter',
		disabled: reason !== undefined,
		reason,
		run: () => {
			if (reason) return;
			phoneState.state.dial(person, phone);
		}
	};
}
