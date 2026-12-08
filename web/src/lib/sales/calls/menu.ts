/**
 * The Call entry of a phone-number menu. Owner: lane C (it replaces the body, never the
 * signature). The foundation's default is "Call from my phone": it opens the phone's dialler
 * and then the wrap-up card, so the call is still logged (design §7.2).
 */
import type { MenuItem, PersonRef, PhoneRef } from '../types';
import { wrapUp } from '../wrapup.svelte';

export function callItem(person: PersonRef, phone: PhoneRef): MenuItem {
	const other = wrapUp.pending && wrapUp.pending.personId !== person.id;
	const reason = person.do_not_contact
		? 'Do not contact'
		: !phone.valid
			? 'Not a valid number'
			: other
				? 'Wrap up the last call first'
				: undefined;
	return {
		label: 'Call from my phone',
		disabled: reason !== undefined,
		reason,
		run: () => {
			if (reason) return;
			window.location.href = `tel:${phone.e164}`;
			wrapUp.open({ personId: person.id, source: 'phone' });
		}
	};
}
