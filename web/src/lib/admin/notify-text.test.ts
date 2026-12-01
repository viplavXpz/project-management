import { describe, expect, it } from 'vitest';
import {
	bounceSentence,
	complaintSentence,
	eventLabel,
	percent,
	queueSentence,
	templatesSentence,
	unreachableReasons,
	whatsappSentence
} from './notify-text';

const email = {
	live: true,
	paused: null,
	sends_30d: 340,
	bounces_30d: 2,
	complaints_30d: 1,
	bounce_rate: 2 / 340,
	complaint_rate: 1 / 340,
	bounce_limit: 0.05,
	complaint_limit: 0.0025,
	min_sends: 200
};

describe('admin notification sentences', () => {
	it('says bounces in plain words', () => {
		expect(bounceSentence(email)).toBe('2 of 340 emails bounced in 30 days (0.59%).');
		expect(bounceSentence({ ...email, sends_30d: 0, bounces_30d: 0 })).toBe(
			'No notification emails sent in the last 30 days.'
		);
		expect(bounceSentence({ ...email, sends_30d: 1, bounces_30d: 0, bounce_rate: 0 })).toBe(
			'0 of 1 email bounced in 30 days (0%).'
		);
	});

	it('says complaints, or nothing when nothing was sent', () => {
		expect(complaintSentence(email)).toBe(
			'1 person complained about the 340 emails sent in 30 days (0.29%).'
		);
		expect(complaintSentence({ ...email, complaints_30d: 3 })).toContain('3 people complained');
		expect(complaintSentence({ ...email, sends_30d: 0 })).toBe('');
	});

	it('shows only the digits that matter', () => {
		expect(percent(0.05)).toBe('5%');
		expect(percent(0.0025)).toBe('0.25%');
		expect(percent(0.006)).toBe('0.6%');
	});

	it('says WhatsApp use against its limit and the templates', () => {
		const w = { live: true, unique_24h: 12, limit: 250, templates_approved: 3, templates_total: 17 };
		expect(whatsappSentence(w)).toContain('12 of 250 people');
		expect(whatsappSentence(w)).toContain('once 225 is reached');
		expect(templatesSentence(w)).toContain('3 of 17');
		expect(templatesSentence({ ...w, templates_approved: 17 })).toContain('All 17');
	});

	it('names events and reasons without codes', () => {
		expect(eventLabel('plan_sent')).toBe('The plan was sent');
		expect(eventLabel('client_late')).toBe('Client late');
		const person = {
			user_id: 'u',
			name: 'Riya',
			email_suppressed: { reason: 'bounce', address: 'riya@kestrel.com', at: '2026-12-01T00:00:00Z' },
			whatsapp_opted_out: true,
			whatsapp_unreachable: false
		};
		const reasons = unreachableReasons(person);
		expect(reasons).toHaveLength(2);
		expect(reasons[0]).toContain('riya@kestrel.com');
		expect(unreachableReasons({ ...person, email_suppressed: null, whatsapp_opted_out: false, whatsapp_unreachable: true })).toEqual([
			'WhatsApp cannot deliver to this number.'
		]);
	});
});

describe('the queue (P-9)', () => {
	it('counts held and queued messages in words', () => {
		expect(queueSentence({ held: 0, queued: 0 })).toBe('Nothing is waiting to be sent.');
		expect(queueSentence({ held: 2, queued: 1 })).toBe('1 message is queued to send and 2 are held (quiet hours or paused email).');
		expect(queueSentence({ held: 1, queued: 0 })).toBe('1 message is held (quiet hours or paused email).');
		expect(queueSentence({ held: 0, queued: 4 })).toBe('4 messages are queued to send.');
		expect(queueSentence(undefined)).toBe('');
	});
});
