import { describe, expect, it } from 'vitest';
import { NOT_NOTIFIED, clientNotified, planNotified } from './sending';

describe('what the studio is told about notifying the client (STUDIO-3)', () => {
	it('follows the sending configuration', () => {
		expect(clientNotified({ email: true, whatsapp: true })).toBe('The client is notified by email and WhatsApp.');
		expect(clientNotified({ email: true, whatsapp: false })).toBe('The client is notified by email.');
		expect(clientNotified({ email: false, whatsapp: true })).toBe('The client is notified on WhatsApp.');
		expect(clientNotified({ email: false, whatsapp: false })).toBe(NOT_NOTIFIED);
		expect(clientNotified(null)).toBe(NOT_NOTIFIED);
	});
	it('never says nothing notifies them while mail goes out', () => {
		expect(planNotified({ email: true, whatsapp: false })).not.toMatch(/Nothing notifies/);
		expect(planNotified({ email: false, whatsapp: false })).toMatch(/Nothing notifies them yet/);
	});
});
