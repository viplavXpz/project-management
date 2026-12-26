import { describe, expect, it } from 'vitest';
import { contactLine, contactWarning } from './contact';

describe('contactWarning', () => {
	it('warns about none, a deactivated and a no longer eligible contact', () => {
		expect(contactWarning(null)).toMatch(/No client contact/);
		expect(contactWarning({ name: 'Lena', active: false, eligible: false })).toBe(
			'Lena is deactivated: choose another contact. The client sees no name or button.'
		);
		// Review 11.1: the client always sees a studio person; the warning names who, until a contact is chosen.
		expect(contactWarning(null, 'Asha Rao')).toBe('No client contact chosen. Until then the client sees Asha Rao.');
		expect(contactWarning({ name: 'Lena', active: false, eligible: false }, 'Asha Rao')).toBe(
			'Lena is deactivated: choose another contact. Until then the client sees Asha Rao.'
		);
		expect(contactWarning({ name: 'Lena', active: true, eligible: false })).toMatch(/can no longer/);
		expect(contactWarning({ name: 'Lena', active: true, eligible: true })).toBeNull();
	});
	it('never mentions WhatsApp (owner decision of 1 Dec)', () => {
		for (const c of [null, { name: 'L', active: false, eligible: false }])
			expect(contactWarning(c) ?? '').not.toMatch(/whatsapp/i);
	});
});

describe('contactLine (round 4, 7.7)', () => {
	it('names the contact, and leaves no contact to the warning alone', () => {
		expect(contactLine({ name: 'Lena' })).toBe('Lena');
		expect(contactLine(null)).toBeNull();
		expect(contactWarning(null, 'Asha')).toBe('No client contact chosen. Until then the client sees Asha.');
	});
});
