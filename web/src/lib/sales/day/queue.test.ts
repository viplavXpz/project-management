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
	ready,
	readyCount,
	firstPerson,
	rowDate,
	rowDetail,
	shouldAutoCall,
	shouldTopUp,
	showTheirTime,
	statusName,
	toCallLine,
	todayStatus,
	triesLine,
	HEADINGS
} from './today';
import { SECTION_LABELS } from './table/rows';

const section = (key: string, n: number, total = n) => ({
	key,
	label: key,
	total,
	items: Array.from({ length: n }, (_, i) => ({ person_id: `${key}${i}` }))
});

describe('Today as one queue', () => {
	it('keeps the call order and names the sections the way the rep says them', () => {
		// D1: leads who replied come first; rule B (23 Dec 2026): Priority and New leads, the keys kept.
		const q = queueSections([section('replied', 1), section('due', 2), section('timed', 1), section('retry', 3), section('fresh', 4)]);
		expect(q.map((s) => s.heading)).toEqual(['Replied', 'Priority', 'Timed call-backs', 'Try again', 'New leads']);
	});
	it("shares its headings with Today's table, and its words for a status", () => {
		expect(HEADINGS).toEqual({ replied: 'Replied', due: 'Priority', timed: 'Timed call-backs', retry: 'Try again', fresh: 'New leads' });
		expect(Object.keys(HEADINGS).map((k) => SECTION_LABELS[k])).toEqual(Object.values(HEADINGS));
		expect(SECTION_LABELS.done).toBe('Done today');
		expect(todayStatus('FU', 'Fresh Unqualified Lead')).toBe('New lead');
		expect(todayStatus('UNKNOWN', 'Unknown')).toBe('New lead');
		expect(todayStatus('CB', 'Call Back')).toBe('Call Back');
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
		expect(doneLine({ status_label: 'Call back', follow_up_on: '2026-12-14', follow_up_time: '10:30:00' })).toBe('Call back, next action Mon 14 Dec, 10:30');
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

describe('one rule for "Next up", "Open first lead" and "N leads ready" (round 7, 2.6)', () => {
	const at = { day: '2026-12-27', now: Date.parse('2026-12-27T06:00:00Z') };
	// Held back until 09:00 on the lead's clock (an hour from now).
	const held = { person_id: 'h', worked: false, calls_from: '2026-12-27T07:00:00Z' };
	const worked = { person_id: 'w', worked: true };
	const open = { person_id: 'o', worked: false };
	it('passes over a row worked for now, held back or done here', () => {
		expect(ready(open, at)).toBe(true);
		expect(ready(worked, at)).toBe(false);
		expect(ready(held, at)).toBe(false);
		expect(ready({ ...open, done: true }, at)).toBe(false);
	});
	it('counts as ready only the rows "Open first lead" would open, and the ones beyond the list', () => {
		const today = { target: 50, sections: [{ total: 3, items: [worked, held, open] }, { total: 120, items: [{ person_id: 'f0' }] }] };
		// 3 listed less the worked and the held one, plus all 120 new leads.
		expect(readyCount(today, at)).toBe(121);
		expect(firstPerson(today, at)).toBe('o');
		expect(readyCount({ target: 50, sections: [{ total: 2, items: [worked, held] }] }, at)).toBe(0);
		expect(firstPerson({ target: 50, sections: [{ total: 2, items: [worked, held] }] }, at)).toBeNull();
	});
});

describe('asking for fresh leads (FIND-2)', () => {
	const ok = { takesLeads: true, viewing: false, preview: false, short: true };
	it('asks when the rep takes leads and the day is short', () => {
		expect(shouldTopUp(ok)).toBe(true);
	});
	it('never asks in a preview (the API refuses a write there with 403) nor when viewing a rep\'s day', () => {
		expect(shouldTopUp({ ...ok, preview: true })).toBe(false);
		expect(shouldTopUp({ ...ok, viewing: true })).toBe(false);
	});
	it('does not ask for the lead or Admin, nor when the day is full', () => {
		expect(shouldTopUp({ ...ok, takesLeads: false })).toBe(false);
		expect(shouldTopUp({ ...ok, short: false })).toBe(false);
	});
});

describe('a Today row (UI review finding 2)', () => {
	// The rep is in India (UTC+5:30); 06:00 UTC is 11:30 am for them. A person in London is at 6:00 am.
	const now = new Date('2026-12-11T06:00:00Z');
	const row = (over: Record<string, unknown> = {}) => ({
		company_name: 'Lumen Audio',
		job_title: null as string | null,
		last_note: null as string | null,
		reason: 'today',
		local_time: '11:30 am',
		inside_hours: true,
		status: 'CB',
		...over
	});

	it('a follow-up says the company, the try and the last note, no time when it is the rep\'s own', () => {
		expect(rowDetail(row({ reason: 'attempt 2 of 5', last_note: 'Liked the mixer film.' }), 'Asia/Kolkata', now)).toBe(
			'Lumen Audio · try 2 of 5 · “Liked the mixer film.”'
		);
	});
	it('a fresh lead says the job title, the company and their time when it differs', () => {
		expect(
			rowDetail(row({ reason: 'new', status: 'UNKNOWN', job_title: 'Head of Marketing', company_name: 'Brightleaf Appliances', local_time: '2:40 pm' }), 'Asia/Kolkata', now)
		).toBe('Head of Marketing · Brightleaf Appliances · 2:40 pm their time');
	});
	it('leaves out what is not known, and never a raw "new"', () => {
		expect(rowDetail(row({ reason: 'new', company_name: null }), 'Asia/Kolkata', now)).toBe('');
		expect(rowDetail(row({ reason: 'new', company_name: null, job_title: 'CEO' }), 'Asia/Kolkata', now)).toBe('CEO');
	});
	it('says when their time is outside working hours, short enough for a phone line', () => {
		expect(rowDetail(row({ local_time: '06:17', inside_hours: false }), 'Asia/Kolkata', now)).toBe('Outside their hours · 06:17 · Lumen Audio');
	});
	it('ends with the colleague the rep covers for', () => {
		expect(rowDetail(row({ reason: 'attempt 3 of 4 · covering for Asha' }), 'Asia/Kolkata', now)).toBe('Lumen Audio · try 3 of 4 · covering for Asha');
		expect(rowDetail(row({ reason: 'new · covering for Asha' }), 'Asia/Kolkata', now)).toBe('Lumen Audio · covering for Asha');
	});
});

describe('a Today row\'s date column', () => {
	it('is the reason in words: how late, today, the time', () => {
		expect(rowDate('2 days late')).toBe('2 days late');
		expect(rowDate('today')).toBe('Today');
		expect(rowDate('3:30 pm')).toBe('3:30 pm');
	});
	it('is empty for a fresh lead ("new") and for a try, which the detail says', () => {
		expect(rowDate('new')).toBe('');
		expect(rowDate('attempt 3 of 4')).toBe('');
	});
	it('leaves who the rep covers for to the detail', () => {
		expect(rowDate('2 days late · covering for Asha')).toBe('2 days late');
		expect(rowDate('new · covering for Asha')).toBe('');
		expect(rowDate('attempt 3 of 4 · covering for Asha')).toBe('');
	});
});

describe('the count of people to call', () => {
	it('says how many are listed', () => {
		expect(toCallLine(17)).toBe('17 to call today');
	});
});
