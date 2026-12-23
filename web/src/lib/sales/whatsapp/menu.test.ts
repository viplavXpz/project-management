import { describe, expect, it } from 'vitest';
import type { PersonRef, PhoneRef } from '../types';
import { whatsappHref, whatsappItem } from './menu';

const person: PersonRef = { id: 'p1', name: 'Anita Rao', company_name: 'Brightleaf', do_not_contact: false, whatsapp_opt_out: false };
const main: PhoneRef = { id: 'ph1', e164: '+919876501234', is_main: true, valid: true };
const other: PhoneRef = { id: 'ph2', e164: '+919876509999', is_main: false, valid: true };

describe('the WhatsApp menu item', () => {
	it('is_on_for_the_main_number', () => {
		const item = whatsappItem(person, main);
		expect(item?.label).toBe('WhatsApp');
		expect(item?.disabled).toBe(false);
		expect(item?.reason).toBeUndefined();
	});

	it('is_disabled_on_other_numbers_and_says_why', () => {
		const item = whatsappItem(person, other);
		expect(item?.disabled).toBe(true);
		expect(item?.reason).toBe('WhatsApp uses the main number');
	});

	it('is_disabled_when_opted_out_or_do_not_contact', () => {
		expect(whatsappItem({ ...person, whatsapp_opt_out: true }, main)?.reason).toBe('Opted out of WhatsApp');
		expect(whatsappItem({ ...person, do_not_contact: true }, main)?.reason).toBe('Marked do not contact');
		// Do not contact is the stronger reason.
		expect(whatsappItem({ ...person, do_not_contact: true, whatsapp_opt_out: true }, main)?.reason).toBe('Marked do not contact');
	});

	it('is_disabled_for_a_number_that_is_not_valid', () => {
		expect(whatsappItem(person, { ...main, valid: false })?.reason).toBe('Not a number we can use');
	});

	it('opens_the_person_on_the_whatsapp_tab_with_the_box_ready', () => {
		expect(whatsappHref('p1')).toBe('/sales/people/p1?tab=whatsapp&compose=1');
	});
});
