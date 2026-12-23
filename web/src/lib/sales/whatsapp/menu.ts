/**
 * The WhatsApp entry of a phone-number menu (main number only). Owner: lane D. A disabled entry
 * says why: another number, opted out, do not contact.
 */
import type { MenuItem, PersonRef, PhoneRef } from '../types';

/** Where the entry goes: the person's page on its WhatsApp tab, with the box ready. */
export function whatsappHref(personId: string): string {
	return `/sales/people/${personId}?tab=whatsapp&compose=1`;
}

export function whatsappItem(person: PersonRef, phone: PhoneRef): MenuItem | null {
	const reason = person.do_not_contact
		? 'Marked do not contact'
		: person.whatsapp_opt_out
			? 'Opted out of WhatsApp'
			: !phone.is_main
				? 'WhatsApp uses the main number'
				: !phone.valid
					? 'Not a number we can use'
					: undefined;
	return {
		label: 'WhatsApp',
		disabled: reason !== undefined,
		reason,
		run: () => {
			if (reason) return;
			window.location.assign(whatsappHref(person.id));
		}
	};
}
