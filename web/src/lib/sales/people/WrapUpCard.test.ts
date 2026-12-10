import { describe, expect, it } from 'vitest';
import {
	OPEN_CARD,
	bodyFor,
	buttonsFor,
	comesBackText,
	connectedHeading,
	destination,
	formFor,
	noAnswerHeading,
	onEscape,
	pillText,
	shrinksOn,
	saveDisabled
} from './wrapup-form';

describe('which form', () => {
	it('shows the no-answer form when the call did not connect, with its four buttons', () => {
		expect(formFor(false)).toBe('no_answer');
		expect(buttonsFor('no_answer')).toEqual([
			'Save and next',
			'Call again',
			'WhatsApp instead',
			'Call back on…'
		]);
	});
	it('shows the status buttons form when it connected', () => {
		expect(formFor(true)).toBe('connected');
		expect(buttonsFor('connected')).toContain('Save and next');
		expect(buttonsFor('connected')).toContain('Book meeting');
		// A call-back a few hours on, with no exact time (the sales lead, Dec 2026).
		expect(buttonsFor('connected')).toContain('Later today');
	});
	it('shows a toggle between both while the provider has not said', () => {
		expect(formFor(undefined)).toBe('either');
		expect(formFor(null)).toBe('either');
	});
});

describe('saving', () => {
	it('is off while saving', () => {
		expect(saveDisabled('no_answer', { expanded: true, saving: true }, null)).toBe(true);
		expect(saveDisabled('no_answer', OPEN_CARD, null)).toBe(false);
	});
	it('needs a status for a connected call', () => {
		expect(saveDisabled('connected', OPEN_CARD, null)).toBe(true);
		expect(saveDisabled('connected', OPEN_CARD, { code: 'DC' })).toBe(false);
	});
	it('goes to the next person after a save, or closes when there is none', () => {
		expect(destination({ next_person_id: 'abc' })).toBe('/sales/people/abc');
		expect(destination({ next_person_id: null })).toBeNull();
	});
});

describe('the card', () => {
	it('shrinks to the pill on Escape and is never closed by it', () => {
		const shrunk = onEscape(OPEN_CARD);
		expect(shrunk.expanded).toBe(false);
		expect(onEscape(shrunk).expanded).toBe(false);
	});
	it('escape_inside_a_picker_or_dialog_does_not_shrink_the_card', () => {
		// The date picker, a menu or the Book meeting dialog closes itself and marks the key used.
		expect(shrinksOn({ key: 'Escape', defaultPrevented: true }, true)).toBe(false);
		// Focus is elsewhere on the page (a dialog drawn outside the card, the page itself).
		expect(shrinksOn({ key: 'Escape', defaultPrevented: false }, false)).toBe(false);
		// Escape in the card itself shrinks it; other keys do nothing.
		expect(shrinksOn({ key: 'Escape', defaultPrevented: false }, true)).toBe(true);
		expect(shrinksOn({ key: 'Enter', defaultPrevented: false }, true)).toBe(false);
	});
	it('says how many calls wait', () => {
		expect(pillText()).toBe('1 call to wrap up');
		expect(pillText(2)).toBe('2 calls to wrap up');
	});
});

describe('the words', () => {
	it('headings', () => {
		expect(noAnswerHeading('Sana Iqbal', 3)).toBe('No answer · Sana Iqbal · attempt 3');
		expect(noAnswerHeading('Sana Iqbal', null)).toBe('No answer · Sana Iqbal');
		expect(connectedHeading('Anita Rao', 134)).toBe('Call ended · 2 min 14 s · Anita Rao');
		expect(connectedHeading('Anita Rao', 45)).toBe('Call ended · 45 s · Anita Rao');
		expect(connectedHeading('Anita Rao', null)).toBe('Call ended · Anita Rao');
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
	it('sends a phone call with no id, and nothing but the call-back for a no answer', () => {
		const body = bodyFor({ source: 'phone' }, 'no_answer', { status: null, remark: 'ignored' });
		expect(body).toEqual({ source: 'phone', connected: false });
		const cb = bodyFor({ source: 'phone' }, 'no_answer', {
			status: { code: 'CB', follow_up_on: '2026-12-03' },
			remark: ''
		}, '+919876501234');
		expect(cb).toMatchObject({ connected: false, number_e164: '+919876501234', status: { code: 'CB' } });
	});
});
