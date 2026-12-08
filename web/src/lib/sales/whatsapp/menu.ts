/**
 * The WhatsApp entry of a phone-number menu (main number only). Owner: lane D (it replaces the
 * body, never the signature). Default: no entry.
 */
import type { MenuItem, PersonRef, PhoneRef } from '../types';

export function whatsappItem(person: PersonRef, phone: PhoneRef): MenuItem | null {
	void person;
	void phone;
	return null;
}
