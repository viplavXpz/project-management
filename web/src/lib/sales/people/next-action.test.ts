import { describe, expect, it } from 'vitest';
import { dueAction, nextActionText, speaksForItself, waitingWords } from './next-action';

describe('the next action in words', () => {
	it('an email waiting for a reply', () => {
		expect(
			nextActionText({ follow_up_on: '2026-12-18', follow_up_action: 'email', waiting_for: 'A reply to my email' })
		).toBe('Email on Fri 18 Dec · waiting for a reply to my email');
	});
	it('a call at a time, with nothing to wait for', () => {
		expect(nextActionText({ follow_up_on: '2026-12-18', follow_up_time: '15:30:00', follow_up_action: null })).toBe(
			'Call on Fri 18 Dec, 15:30'
		);
	});
	it('nothing without a date', () => {
		expect(nextActionText({ follow_up_on: null, follow_up_action: 'email' })).toBe('');
	});
	it('the rep’s own words keep an abbreviation as typed', () => {
		expect(waitingWords('PO from Ravi')).toBe('PO from Ravi');
		expect(waitingWords('Costing approval or PO')).toBe('costing approval or PO');
		expect(nextActionText({ follow_up_on: '2026-12-18', follow_up_action: 'whatsapp', waiting_for: 'Signed NDA' })).toBe(
			'WhatsApp on Fri 18 Dec · waiting for signed NDA'
		);
	});
});

describe('which action is due', () => {
	const p = { follow_up_on: '2026-12-14', follow_up_action: 'email' };
	it('yesterday and today are due, tomorrow is not', () => {
		expect(dueAction({ ...p, follow_up_on: '2026-12-13' }, '2026-12-14')).toBe('email');
		expect(dueAction(p, '2026-12-14')).toBe('email');
		expect(dueAction({ ...p, follow_up_on: '2026-12-15' }, '2026-12-14')).toBeNull();
	});
	it('no action is a call, no date is nothing', () => {
		expect(dueAction({ follow_up_on: '2026-12-14', follow_up_action: null }, '2026-12-14')).toBe('call');
		expect(dueAction({ follow_up_on: null }, '2026-12-14')).toBeNull();
	});
	it('a plain call keeps the status words; an email or a wait speaks for itself', () => {
		expect(speaksForItself({ follow_up_on: '2026-12-14', follow_up_action: 'call' })).toBe(false);
		expect(speaksForItself({ follow_up_on: '2026-12-14', follow_up_action: 'call', waiting_for: 'Brief or references' })).toBe(true);
		expect(speaksForItself({ follow_up_on: '2026-12-14', follow_up_action: 'email' })).toBe(true);
	});
});
