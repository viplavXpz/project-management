import { afterEach, describe, expect, it, vi } from 'vitest';
import type { PersonRef, PhoneRef } from '../types';
import { copyItem, firstEnabled, phoneMenuItems } from './phone-menu';

const person: PersonRef = {
	id: 'p1',
	name: 'Anita Rao',
	company_name: 'Brightleaf',
	do_not_contact: false,
	whatsapp_opt_out: false
};
const phone: PhoneRef = { id: 'ph1', e164: '+919876501234', is_main: true, valid: true };

afterEach(() => vi.unstubAllGlobals());

describe('phoneMenuItems', () => {
	it('offers Call, WhatsApp on the main number, and Copy number', () => {
		const items = phoneMenuItems(person, phone);
		expect(items.map((i) => i.label)).toEqual(['Call from my phone', 'WhatsApp', 'Copy number']);
		expect(items.every((i) => !i.disabled)).toBe(true);
	});

	it('disables Call for a person marked do not contact, and says why', () => {
		const items = phoneMenuItems({ ...person, do_not_contact: true }, phone);
		expect(items[0].disabled).toBe(true);
		expect(items[0].reason).toBe('Marked do not contact');
		// WhatsApp is refused too; Enter then runs Copy number, the first one that works.
		expect(firstEnabled(items)?.label).toBe('Copy number');
	});

	it('disables Call for a number that is not valid', () => {
		const items = phoneMenuItems(person, { ...phone, valid: false });
		expect(items[0].disabled).toBe(true);
		expect(items[0].reason).toBe('Not a number we can call');
	});

	it('runs the first enabled item on Enter', () => {
		expect(firstEnabled(phoneMenuItems(person, phone))?.label).toBe('Call from my phone');
		expect(firstEnabled([])).toBeNull();
	});
});

describe('copyItem', () => {
	it('copies the number in international form', () => {
		const writeText = vi.fn().mockResolvedValue(undefined);
		vi.stubGlobal('navigator', { clipboard: { writeText } });
		copyItem(phone).run();
		expect(writeText).toHaveBeenCalledWith('+919876501234');
	});
});
