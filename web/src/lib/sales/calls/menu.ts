/**
 * The Call entry of a phone-number menu (lane C; the foundation's signature).
 *
 * - "Call" when calling is set up for the rep, the number's country is switched on and the
 *   screen is not a phone's: the server starts the call and Exotel rings the rep's phone tab.
 *   Disabled, with the reason, while the phone is offline, a call is in hand or another
 *   person's wrap-up waits.
 * - "Call from my phone" otherwise: it opens the phone's dialler and then the wrap-up card, so
 *   the call is still logged (design §7.2, §8.7).
 *
 * A call starts only from the item (or Enter on it), never from a row click.
 */
import type { MenuItem, PersonRef, PhoneRef } from '../types';
import { wrapUp } from '../wrapup.svelte';
import { countryEnabled, phone as phoneState } from './phone.svelte';

export function callItem(person: PersonRef, phone: PhoneRef): MenuItem {
	const s = phoneState.state;
	const pending = wrapUp.pending;
	const other = pending !== null && pending.personId !== person.id;
	const blocked = person.do_not_contact
		? 'Marked do not contact'
		: !phone.valid
			? 'Not a valid number'
			: other
				? 'Wrap up the last call first'
				: undefined;

	const browser = s.calling && !s.narrow && countryEnabled(phone.e164, s.countries);
	if (!browser) {
		return {
			label: 'Call from my phone',
			disabled: blocked !== undefined,
			reason: blocked,
			run: () => {
				if (blocked) return;
				window.location.href = `tel:${phone.e164}`;
				wrapUp.open({ personId: person.id, source: 'phone', name: person.name });
			}
		};
	}

	const reason =
		blocked ?? (s.busy ? 'You are on a call' : s.dock === 'offline' ? 'Your phone is offline' : undefined);
	return {
		label: 'Call',
		hint: reason ? undefined : s.dock === 'other_tab' ? 'Rings in your phone tab' : 'Enter',
		disabled: reason !== undefined,
		reason,
		run: () => {
			if (reason) return;
			phoneState.state.dial(person, phone);
		}
	};
}
