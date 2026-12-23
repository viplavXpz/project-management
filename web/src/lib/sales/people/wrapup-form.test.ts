import { describe, expect, it } from 'vitest';
import { CLOSED_NO_MOBILE, bodyFor, closedNoMobileText, comesBackText, formFor, noAnswerHeading } from './wrapup-form';

describe('a lead closed for having no mobile', () => {
	it('says so only when the server closed it', () => {
		expect(closedNoMobileText({ closed_no_mobile: true })).toBe(CLOSED_NO_MOBILE);
		expect(CLOSED_NO_MOBILE).toBe('No mobile number, so this lead is closed as No number found.');
		expect(closedNoMobileText({ closed_no_mobile: false })).toBeNull();
		expect(closedNoMobileText({})).toBeNull();
		expect(closedNoMobileText(null)).toBeNull();
	});
});

describe('which form', () => {
	it('is the no-answer form when the call did not connect, the status form when it did, both while unknown', () => {
		expect(formFor(false)).toBe('no_answer');
		expect(formFor(true)).toBe('connected');
		expect(formFor(undefined)).toBe('either');
		expect(formFor(null)).toBe('either');
	});
});

describe('the words', () => {
	it('headings', () => {
		expect(noAnswerHeading('Sana Iqbal', 3)).toBe('No answer · Sana Iqbal · attempt 3');
		expect(noAnswerHeading('Sana Iqbal', null)).toBe('No answer · Sana Iqbal');
	});
	it('says when the person comes back', () => {
		// 2026-12-07 is a Monday.
		expect(comesBackText({ next_try_at: '2026-12-07T03:30:00Z', parked: false })).toBe(
			'Comes back to your list on Monday morning.'
		);
		expect(comesBackText({ next_try_at: null, parked: false })).toBe('');
		expect(comesBackText({ next_try_at: null, parked: true })).toContain('Parked');
	});
});

describe('the request', () => {
	it('sends a browser call by its id, with the status and the trimmed remark', () => {
		const body = bodyFor({ callId: 'c1', source: 'browser' }, 'connected', {
			status: { code: 'CB', follow_up_on: '2026-12-04' },
			remark: '  Liked the film '
		});
		expect(body).toEqual({
			source: 'browser',
			connected: true,
			call_id: 'c1',
			status: { code: 'CB', follow_up_on: '2026-12-04' },
			remark: 'Liked the film'
		});
	});
	it('bodyFor sends client_key from the pending key', () => {
		const body = bodyFor({ source: 'phone', key: 'k-1' }, 'no_answer', { status: null, remark: '' });
		expect(body).toEqual({ source: 'phone', connected: false, client_key: 'k-1' });
	});
	it('bodyFor sends the remark for a no-answer too', () => {
		const body = bodyFor({ source: 'phone' }, 'no_answer', { status: null, remark: ' Left a voicemail ' });
		expect(body).toEqual({ source: 'phone', connected: false, remark: 'Left a voicemail' });
	});
	it('sends a phone call with no id, and nothing but the call-back for a no answer', () => {
		const body = bodyFor({ source: 'phone' }, 'no_answer', { status: null, remark: '' });
		expect(body).toEqual({ source: 'phone', connected: false });
		const cb = bodyFor({ source: 'phone' }, 'no_answer', {
			status: { code: 'CB', follow_up_on: '2026-12-03' },
			remark: ''
		}, '+919876501234');
		expect(cb).toMatchObject({ connected: false, number_e164: '+919876501234', status: { code: 'CB' } });
	});
});
