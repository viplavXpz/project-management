/**
 * The two contact fields of every invitation form (30 Dec 2026): the email the person signs in
 * with, required, and a WhatsApp number, optional, that gets a copy of the invitation.
 */
import { EMAIL_PATTERN } from '$lib/auth/sign-in-tab';

export const INVITE_EMAIL_LABEL = 'Email';
/** Shown with Field's `optional` mark: "WhatsApp number (optional)". */
export const INVITE_PHONE_LABEL = 'WhatsApp number';
export const INVITE_PHONE_HINT = 'We send the invitation there too.';

export const EMAIL_MISSING = 'Enter their email address. They sign in with it.';
export const EMAIL_INVALID = 'Enter a real email address, like name@company.com.';
export const PHONE_INVALID = 'Enter a real WhatsApp number with the country code, or leave it empty.';

/** A WhatsApp number as the forms check it (the server decides what is real). */
export function looksLikePhone(value: string): boolean {
	return /^\+?[\d\s()-]{7,20}$/.test(value) && value.replace(/\D/g, '').length >= 7;
}

export type InviteContact = { email: string; phone?: string };

/** What is wrong with each field ('' when it is fine), and what to send. */
export function checkInviteContact(
	email: string,
	phone: string
): { emailError: string; phoneError: string; contact: InviteContact } {
	const e = email.trim();
	const p = phone.trim();
	const emailError = !e ? EMAIL_MISSING : EMAIL_PATTERN.test(e) ? '' : EMAIL_INVALID;
	const phoneError = !p || looksLikePhone(p) ? '' : PHONE_INVALID;
	return { emailError, phoneError, contact: p ? { email: e, phone: p } : { email: e } };
}
