import { describe, expect, it } from 'vitest';
import { contactMailto, contactWarning, firstName } from './contact';

describe('contactMailto', () => {
	it('names the project in the subject', () => {
		expect(contactMailto({ name: 'Lena Lead', email: 'lena@xperie.nz' }, 'Hero film & more')).toBe(
			'mailto:lena@xperie.nz?subject=About%20Hero%20film%20%26%20more'
		);
	});
	it('gives no link without an email', () => {
		expect(contactMailto({ name: 'Lena' }, 'Alpha')).toBeNull();
		expect(contactMailto({ name: 'Lena', email: '  ' }, 'Alpha')).toBeNull();
	});
});

describe('firstName', () => {
	it('takes the first word', () => {
		expect(firstName('Lena Lead')).toBe('Lena');
		expect(firstName(' Lena ')).toBe('Lena');
	});
});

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
