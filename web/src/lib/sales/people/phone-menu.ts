/** The items of the menu on every phone number (design §7.2): Call, WhatsApp on the main number,
 *  Copy number. Pure, so it runs in the unit tests; `PhoneMenu.svelte` draws it. */
import { askingFirst } from '../calls/calling-hours.svelte';
import { callItem } from '../calls/menu';
import type { MenuItem, PersonRef, PhoneRef } from '../types';
import { whatsappItem } from '../whatsapp/menu';

/** Copy the number in international form to the clipboard. */
export function copyItem(phone: PhoneRef): MenuItem {
	return {
		label: 'Copy number',
		run: () => {
			void navigator.clipboard?.writeText(phone.e164);
		}
	};
}

/** Call (lane C decides its words; outside calling hours it asks first), WhatsApp (lane D; the main number only), Copy number. A person
 *  marked do not contact cannot be called: the item stays, disabled, and says why. */
export function phoneMenuItems(person: PersonRef, phone: PhoneRef): MenuItem[] {
	let call = callItem(person, phone);
	if (person.do_not_contact) {
		call = { ...call, disabled: true, reason: 'Marked do not contact' };
	}
	// Outside the lead's calling hours it asks first, as Call on the lead page does.
	call = askingFirst(call, { name: person.name, time_zone: person.time_zone, country: person.country, e164: phone.e164 });
	const items: MenuItem[] = [call];
	if (phone.is_main) {
		const wa = whatsappItem(person, phone);
		if (wa) items.push(wa);
	}
	items.push(copyItem(phone));
	return items;
}

/** What Enter does: the first item that is not disabled. */
export function firstEnabled(items: MenuItem[]): MenuItem | null {
	return items.find((i) => !i.disabled) ?? null;
}
