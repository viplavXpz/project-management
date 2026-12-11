import { describe, expect, it } from 'vitest';
import {
	callHref,
	clockMinutes,
	doneLine,
	lastNoteLine,
	nextAfter,
	progressLine,
	progressPercent,
	queueSections,
	shouldAutoCall,
	showTheirTime,
	statusName,
	triesLine
} from './today';

const section = (key: string, n: number, total = n) => ({
	key,
	label: key,
	total,
	items: Array.from({ length: n }, (_, i) => ({ person_id: `${key}${i}` }))
});

describe('Today as one queue', () => {
	it('keeps the call order and names the sections the way the rep says them', () => {
		const q = queueSections([section('due', 2), section('timed', 1), section('retry', 3), section('fresh', 4)]);
		expect(q.map((s) => s.heading)).toEqual(['Late and due', 'Call back at a set time', 'Try again', 'Fresh']);
	});
	it('leaves out a section with nobody in it (no empty boxes)', () => {
		const q = queueSections([section('due', 0), section('timed', 1), section('retry', 0), section('fresh', 2)]);
		expect(q.map((s) => s.key)).toEqual(['timed', 'fresh']);
	});
	it('is empty when nobody is left', () => {
		expect(queueSections([section('due', 0), section('fresh', 0)])).toEqual([]);
	});
	it('says how many more there are than shown', () => {
		const q = queueSections([section('fresh', 100, 130)]);
		expect(q[0].more).toBe(30);
		expect(queueSections([section('fresh', 5)])[0].more).toBe(0);
	});
	it('uses the server label for a section it does not know', () => {
		const q = queueSections([{ ...section('extra', 1), label: 'Something new' }]);
		expect(q[0].heading).toBe('Something new');
	});
});

describe('the progress header', () => {
	it('says 18 of 50 called', () => {
		expect(progressLine(18, 50)).toBe('18 of 50 called');
	});
	it('fills the thin bar by the share called, never past full', () => {
		expect(progressPercent(18, 50)).toBe(36);
		expect(progressPercent(60, 50)).toBe(100);
		expect(progressPercent(0, 50)).toBe(0);
		expect(progressPercent(5, 0)).toBe(0);
	});
});

describe('calling from a row', () => {
	it('opens the lead and asks for the call', () => {
		expect(callHref('p1')).toBe('/sales/people/p1?call=1&queue=today');
	});
	it('the lead page dials only when asked to, once', () => {
		expect(shouldAutoCall(new URLSearchParams('call=1'))).toBe(true);
		expect(shouldAutoCall(new URLSearchParams('tab=email'))).toBe(false);
		expect(shouldAutoCall(new URLSearchParams(''))).toBe(false);
	});
});

describe('a status is shown by its name', () => {
	const defs = [
		{ code: 'CB', label: 'Call back' },
		{ code: 'UNKNOWN', label: 'New lead' }
	];
	it('finds the name', () => {
		expect(statusName(defs, 'CB')).toBe('Call back');
	});
	it('never shows a raw code or UNKNOWN when the name is not known yet', () => {
		expect(statusName(defs, 'XX')).toBe('');
		expect(statusName([], 'CB')).toBe('');
		expect(statusName(defs, 'UNKNOWN')).toBe('New lead');
	});
});

describe('their time is shown only when it differs', () => {
	it('reads a clock', () => {
		expect(clockMinutes('11:20 am')).toBe(11 * 60 + 20);
		expect(clockMinutes('12:05 am')).toBe(5);
		expect(clockMinutes('12:30 pm')).toBe(12 * 60 + 30);
		expect(clockMinutes('4:45 pm')).toBe(16 * 60 + 45);
		expect(clockMinutes('')).toBeNull();
	});
	it('hides it when it is the rep\'s own time, within a minute', () => {
		expect(showTheirTime('11:20 am', '11:20 am')).toBe(false);
		expect(showTheirTime('11:21 am', '11:20 am')).toBe(false);
		expect(showTheirTime('11:23 am', '11:20 am')).toBe(true);
		expect(showTheirTime('4:50 pm', '11:20 am')).toBe(true);
	});
	it('handles midnight', () => {
		expect(showTheirTime('12:00 am', '11:59 pm')).toBe(false);
	});
	it('shows nothing when their time is not known', () => {
		expect(showTheirTime('', '11:20 am')).toBe(false);
	});
});

describe('lines of a row', () => {
	it('keeps the last note to one line', () => {
		expect(lastNoteLine('Asked for the deck.\nWill call Monday.')).toBe('Asked for the deck. Will call Monday.');
		expect(lastNoteLine(null)).toBe('');
		expect(lastNoteLine('x'.repeat(200)).length).toBeLessThanOrEqual(120);
	});
	it('says tries only when there are some, with the limit when known', () => {
		expect(triesLine(2, 5)).toBe('2 of 5');
		expect(triesLine(2, undefined)).toBe('');
		expect(triesLine(0, 5)).toBe('');
	});
});

describe('done today', () => {
	it('says what was set, and until when', () => {
		expect(doneLine({ status_label: 'Call back', follow_up_on: '2026-12-14', follow_up_time: '10:30:00' })).toBe('Call back, follow up Mon 14 Dec 10:30');
		expect(doneLine({ status_label: 'Not interested', follow_up_on: null, follow_up_time: null })).toBe('Not interested');
		expect(doneLine({ status_label: null, follow_up_on: null, follow_up_time: null })).toBe('');
	});
});

describe('the next lead after a hand-logged outcome', () => {
	const day = { sections: [section('due', 2), section('fresh', 1)] };
	it('is the first one in the queue who is not this lead', () => {
		expect(nextAfter(day, 'due0')).toBe('due1');
		expect(nextAfter(day, 'other')).toBe('due0');
	});
	it('is nobody when this lead was the last', () => {
		expect(nextAfter({ sections: [section('fresh', 1)] }, 'fresh0')).toBeNull();
	});
});
