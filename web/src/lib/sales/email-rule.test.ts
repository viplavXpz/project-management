import { describe, expect, it } from 'vitest';
import { EMAIL_INVALID, cleanEmail, emailLabel, emailMissing, emailStep, emailWhy, needsEmail } from './email-rule';

describe('the client email rule', () => {
	it('only Mail brochure and Meeting scheduled need an email', () => {
		expect(needsEmail('MB')).toBe(true);
		expect(needsEmail('MS')).toBe(true);
		for (const c of ['CB', 'FP', 'DC', 'NR', 'NI', 'mb', '', null, undefined]) expect(needsEmail(c), String(c)).toBe(false);
	});

	it('missing is none, blank or bounced; opted out is present', () => {
		expect(emailMissing({ email: null })).toBe(true);
		expect(emailMissing({ email: '  ' })).toBe(true);
		expect(emailMissing({ email: 'a@b.in', email_bounced: true })).toBe(true);
		expect(emailMissing({ email: 'a@b.in', email_bounced: false })).toBe(false);
	});

	it('cleans an email as the server does', () => {
		expect(cleanEmail('  Anita@Brightleaf.IN ')).toBe('anita@brightleaf.in');
		for (const bad of ['', 'anita', 'a@b', 'a@@b.in', 'a b@c.in', 'a,b@c.in', '@b.in', 'a@.b.in', 'a@b.in.', `${'a'.repeat(250)}@b.in`]) expect(cleanEmail(bad), bad).toBeNull();
	});
});

describe('the email step of a status form', () => {
	const base = { email: null, bounced: false, typed: '' };

	it('asks on MB or MS when the lead has no email, and waits for a valid one', () => {
		const s = emailStep({ ...base, code: 'MB' });
		expect(s).toEqual({ ask: true, ok: false, send: null, why: "Type the client's email first." });
		expect(emailStep({ ...base, code: 'MS', typed: 'anita@' }).why).toBe('Type a full email address, like name@company.com.');
		expect(emailStep({ ...base, code: 'MS', typed: ' Anita@Brightleaf.in ' })).toEqual({ ask: true, ok: true, send: 'anita@brightleaf.in', why: '' });
	});

	it('asks when the email on file bounced', () => {
		expect(emailStep({ code: 'MB', email: 'old@b.in', bounced: true, typed: '' }).ask).toBe(true);
	});

	it('shows nothing extra when the email is there or the status needs none', () => {
		expect(emailStep({ code: 'MB', email: 'a@b.in', bounced: false, typed: '' })).toEqual({ ask: false, ok: true, send: null, why: '' });
		expect(emailStep({ ...base, code: 'CB' }).ask).toBe(false);
		expect(emailStep({ ...base, code: null }).ask).toBe(false);
	});

	it('asks after the server refused for the email, even with one on this page', () => {
		expect(emailStep({ code: 'MS', email: 'a@b.in', bounced: false, typed: '', refused: true }).ask).toBe(true);
	});

	it('a meeting booked from the form gives the lead its email: nothing asked, nothing sent over it', () => {
		// Typed in the form, then invited by the booking window (review, 23 Dec: never asked twice).
		const s = emailStep({ ...base, code: 'MS', typed: 'anita@b.in', booked: 'anita@b.in' });
		expect(s).toEqual({ ask: false, ok: true, send: null, why: '' });
		// The booking invited another address than the form's half-typed one: the form keeps quiet.
		expect(emailStep({ code: 'MS', email: 'old@b.in', bounced: true, typed: 'anit', booked: 'anita@b.in' }).send).toBeNull();
		// Even after a refusal: the booking saved the address.
		expect(emailStep({ ...base, code: 'MB', refused: true, booked: 'anita@b.in' }).ok).toBe(true);
	});

	it('the box says which status needs the email, on one short line', () => {
		expect(emailLabel('Mail brochure')).toBe("Client's email, needed for Mail brochure");
		expect(emailLabel(null)).toBe("Client's email");
		expect(emailWhy('')).toBe("Type the client's email first.");
		expect(emailWhy('client@')).toBe(EMAIL_INVALID);
	});
});
