import { describe, expect, it } from 'vitest';
import { contactWarning } from './contact';

describe('contactWarning', () => {
	it('warns about none, a deactivated and a no longer eligible contact', () => {
		expect(contactWarning(null)).toMatch(/No client contact/);
		expect(contactWarning({ name: 'Lena', active: false, eligible: false })).toBe(
			'Lena is deactivated: choose another contact.'
		);
		expect(contactWarning({ name: 'Lena', active: true, eligible: false })).toMatch(/can no longer/);
		expect(contactWarning({ name: 'Lena', active: true, eligible: true })).toBeNull();
	});
	it('never mentions WhatsApp (owner decision of 1 Dec)', () => {
		for (const c of [null, { name: 'L', active: false, eligible: false }])
			expect(contactWarning(c) ?? '').not.toMatch(/whatsapp/i);
	});
});
