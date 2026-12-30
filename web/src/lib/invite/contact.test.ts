import { describe, expect, it } from 'vitest';
import { EMAIL_INVALID, EMAIL_MISSING, PHONE_INVALID, checkInviteContact } from './contact';

describe('checkInviteContact', () => {
	it('needs an email; the WhatsApp number is optional', () => {
		expect(checkInviteContact(' riya@kestrel.com ', '')).toEqual({
			emailError: '',
			phoneError: '',
			contact: { email: 'riya@kestrel.com' }
		});
		expect(checkInviteContact('', '+91 98765 43210').emailError).toBe(EMAIL_MISSING);
		expect(checkInviteContact('riya@', '').emailError).toBe(EMAIL_INVALID);
		// A phone number is not an email.
		expect(checkInviteContact('+919876543210', '').emailError).toBe(EMAIL_INVALID);
	});
	it('sends a WhatsApp number given beside the email', () => {
		expect(checkInviteContact('riya@kestrel.com', ' +91 98765 43210 ')).toEqual({
			emailError: '',
			phoneError: '',
			contact: { email: 'riya@kestrel.com', phone: '+91 98765 43210' }
		});
		expect(checkInviteContact('riya@kestrel.com', '12').phoneError).toBe(PHONE_INVALID);
		expect(checkInviteContact('riya@kestrel.com', 'riya@kestrel.com').phoneError).toBe(PHONE_INVALID);
	});
});
