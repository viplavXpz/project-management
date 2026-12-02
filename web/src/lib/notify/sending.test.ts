import { describe, expect, it } from 'vitest';
import { NOT_NOTIFIED, clientNotified, planNotified, planTold, reachOf } from './sending';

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

	describe('invited people who have not signed in get no message', () => {
		const both = { email: true, whatsapp: true };
		const p = (name: string, status: string) => ({ name, status });
		it('says so when nobody is active and someone is invited', () => {
			const r = reachOf([p('Maya', 'invited')]);
			expect(clientNotified(both, r)).toBe('Maya has not signed in yet, so they get no message about this. Send them the link.');
			expect(planNotified(both, r)).toBe('Maya has not signed in yet, so they get no message about this. Send them the link.');
		});
		it('names two, then counts the rest', () => {
			expect(clientNotified(both, reachOf([p('Maya', 'invited'), p('Ben', 'expired')]))).toBe(
				'Maya and Ben have not signed in yet, so they get no message about this. Send them the link.'
			);
			expect(clientNotified(both, reachOf([p('A', 'invited'), p('B', 'invited'), p('C', 'invited'), p('D', 'invited')]))).toBe(
				'A, B and 2 more have not signed in yet, so they get no message about this. Send them the link.'
			);
		});
		it('keeps the hand-sending words with nobody, and ignores withdrawn people', () => {
			expect(clientNotified(both, reachOf([]))).toBe(NOT_NOTIFIED);
			expect(clientNotified(both, reachOf([p('Maya', 'withdrawn')]))).toBe(NOT_NOTIFIED);
			expect(planNotified(both, reachOf([]))).toMatch(/^Nothing notifies them yet/);
		});
		it('adds the invited to the normal sentence when others are active', () => {
			const r = reachOf([p('Sam', 'active'), p('Maya', 'invited')]);
			expect(clientNotified(both, r)).toBe('The client is notified by email and WhatsApp. Maya has not signed in yet and gets no message.');
			expect(planNotified(both, reachOf([p('Sam', 'active'), p('Maya', 'invited'), p('Ben', 'invited')]))).toBe(
				'They are notified by email and WhatsApp. Maya and Ben have not signed in yet and get no message.'
			);
		});
		it('says that the invitation carries the plan', () => {
			const only = reachOf([p('Maya', 'invited')]);
			expect(planTold(both, only, true)).toBe(
				'Maya has not signed in yet: the invitation goes to them again, with the plan in it.'
			);
			expect(planTold(both, only, true, [{ name: 'Maya', sent: true }])).toBe(
				'Maya has not signed in yet: the invitation went to them again, with the plan in it.'
			);
			expect(planTold(both, only, true, [{ name: 'Maya', sent: false }])).toBe(
				'No more invitation messages can go to Maya today. Send them the link.'
			);
			const some = reachOf([p('Sam', 'active'), p('Maya', 'invited')]);
			expect(planTold(both, some, true)).toBe(
				'They are notified by email and WhatsApp. Maya has not signed in yet: the invitation goes to them again, with the plan in it.'
			);
			expect(planTold(both, reachOf([p('Sam', 'active')]), true, [])).toBe('They are notified by email and WhatsApp.');
			// Someone who may not invite sends no invitation.
			expect(planTold(both, only, false)).toBe(planNotified(both, only));
		});
		it('keeps today’s words when people are unknown', () => {
			expect(clientNotified(both, null)).toBe('The client is notified by email and WhatsApp.');
		});
	});
});
