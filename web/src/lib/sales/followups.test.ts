import { describe, expect, it } from 'vitest';
import {
	FOLLOW_UP_WA_MESSAGES,
	NOBODY,
	closerBody,
	closerOptions,
	hoursProblem,
	laterTodayBody,
	laterTodayText,
	sdrText,
	templateOptions
} from './followups';
import { comesBackText } from './people/wrapup-form';

describe('later today', () => {
	it('sends a connected call with later_today and the remark, never a status of its own', () => {
		expect(laterTodayBody({ callId: 'c1', source: 'browser' }, '  Busy, call later ')).toEqual({
			source: 'browser',
			connected: true,
			call_id: 'c1',
			later_today: true,
			remark: 'Busy, call later'
		});
		expect(laterTodayBody({ callId: undefined, source: 'phone' }, '')).toEqual({
			source: 'phone',
			connected: true,
			later_today: true
		});
	});

	it('says when the person comes back, on the rep clock', () => {
		const now = new Date('2026-12-09T05:37:00Z'); // 11:07 in India
		expect(laterTodayText({ follow_up_on: '2026-12-09', follow_up_time: '14:07:00' }, now, 'Asia/Kolkata')).toBe(
			'Back on your list at 14:07'
		);
		expect(laterTodayText({ follow_up_on: '2026-12-10', follow_up_time: '09:00:00' }, now, 'Asia/Kolkata')).toBe(
			'Back on your list Thursday at 09:00'
		);
		// A London rep late on Wednesday: still Wednesday there.
		const late = new Date('2026-12-09T23:30:00Z');
		expect(laterTodayText({ follow_up_on: '2026-12-10', follow_up_time: '09:00:00' }, late, 'Europe/London')).toBe(
			'Back on your list Thursday at 09:00'
		);
		expect(laterTodayText({ follow_up_on: null, follow_up_time: null }, now, 'Asia/Kolkata')).toBe('Call saved');
	});
});

describe('after the tries run out', () => {
	it('says the lead moves on instead of being parked', () => {
		expect(comesBackText({ next_try_at: null, parked: true, moving_on: true })).toBe(
			'Tries used up. The lead goes to another rep, or to the sales manager if nobody is free.'
		);
		expect(comesBackText({ next_try_at: null, parked: true, moving_on: false })).toBe(
			'Parked: too many tries. The sales manager decides what happens next.'
		);
	});
});

describe('the WhatsApp follow-up', () => {
	it('explains each refusal in plain words', () => {
		for (const code of ['opted_out', 'do_not_contact', 'no_main_number', 'unknown_template', 'claim_first']) {
			expect(FOLLOW_UP_WA_MESSAGES[code], code).toMatch(/^[A-Z].*\.$/);
		}
	});
});

describe('follow-up settings', () => {
	it('takes 1 to 8 hours', () => {
		expect(hoursProblem(3)).toBeNull();
		expect(hoursProblem(1)).toBeNull();
		expect(hoursProblem(8)).toBeNull();
		expect(hoursProblem(0)).toBe('Use 1 to 8 hours.');
		expect(hoursProblem(9)).toBe('Use 1 to 8 hours.');
		expect(hoursProblem(2.5)).toBe('Use 1 to 8 hours.');
	});

	it('offers nobody first, then every sales user', () => {
		expect(
			closerOptions([
				{ user_id: 'u1', name: 'Devyani' },
				{ user_id: 'u2', name: 'Lata', is_lead: true }
			])
		).toEqual([
			{ value: NOBODY, label: 'Nobody (leads stay with their rep)' },
			{ value: 'u1', label: 'Devyani' },
			{ value: 'u2', label: 'Lata' }
		]);
	});

	it('sends nobody as null', () => {
		expect(closerBody(NOBODY)).toBeNull();
		expect(closerBody('u1')).toBe('u1');
	});

	it('offers the active templates, and keeps the chosen one even when it is off', () => {
		const t = [
			{ name: 'intro', label: 'Intro', active: true },
			{ name: 'cgi_call_followup', label: 'CGI call follow-up', active: true },
			{ name: 'old', label: 'Old', active: false }
		];
		expect(templateOptions(t, 'intro').map((o) => o.value)).toEqual(['intro', 'cgi_call_followup']);
		expect(templateOptions(t, 'old')).toContainEqual({ value: 'old', label: 'Old (switched off)' });
		// Only Both templates are offered; one saved for one market stays, said so.
		const m = [
			{ name: 'both', label: 'Both', active: true, market: 'both' },
			{ name: 'in', label: 'India only', active: true, market: 'india' },
			{ name: 'plain', label: 'Plain', active: true }
		];
		expect(templateOptions(m, 'plain').map((o) => o.value)).toEqual(['both', 'plain']);
		expect(templateOptions(m, 'in')).toContainEqual({ value: 'in', label: 'India only (one market only)' });
	});
});

describe('who booked the meeting', () => {
	it('names the SDR once the lead went to the closer', () => {
		expect(sdrText({ sdr_name: 'Ravi Rep' })).toBe('Handed over by Ravi Rep');
		expect(sdrText({ sdr_name: 'Ravi Rep', meeting_at: null, meeting_id: null })).toBe('Handed over by Ravi Rep');
		expect(sdrText({ sdr_name: 'Ravi Rep', meeting_at: '2027-01-05T09:30:00Z' })).toBe('Meeting booked by Ravi Rep');
		expect(sdrText({ sdr_name: 'Ravi Rep', meeting_id: 'm1' })).toBe('Meeting booked by Ravi Rep');
		expect(sdrText({ sdr_name: null })).toBe('');
		expect(sdrText({})).toBe('');
	});
});
