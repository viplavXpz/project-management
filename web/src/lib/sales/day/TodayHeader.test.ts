import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { render } from 'svelte/server';
import { describe, expect, it } from 'vitest';
import TodayHeader from './TodayHeader.svelte';
import { actionLabel, backOnListText, callsMade, firstPerson, headerLine, heldLine, isHeld, isShort, nextAfter, nextWake, peopleCalledLine, queueLine, rowDate, rowDetail, splitCalls, viewingLine } from './today';

describe('the Today header', () => {
	it('counts people called against the target', () => {
		expect(headerLine(18, 50)).toBe('18 of 50 called today');
		expect(headerLine(0, 50)).toBe('0 of 50 called today');
	});

	it('says when the target is reached', () => {
		expect(headerLine(50, 50)).toBe('50 of 50 called today. Target reached.');
		expect(headerLine(53, 50)).toBe('53 of 50 called today. Target reached.');
	});

	it('names whose day the lead is viewing', () => {
		expect(viewingLine('Asha Rao')).toBe("You are viewing Asha's day");
		expect(viewingLine('Ravi')).toBe("You are viewing Ravi's day");
	});
});

describe('the counts beside the goal', () => {
	it('labels both, and leaves "due" out where it is not known', () => {
		expect(queueLine(4, 8)).toBe('4 due now · 8 in the queue');
		expect(queueLine(0, 8)).toBe('0 due now · 8 in the queue');
		expect(queueLine(null, 8)).toBe('8 in the queue');
	});
});

describe('walking the day', () => {
	const day = (totals: number[], target = 50) => ({
		target,
		sections: totals.map((t, n) => ({ total: t, items: Array.from({ length: Math.min(t, 2) }, (_, i) => ({ person_id: `s${n}-${i}` })) }))
	});

	it('starts with the first person of the first section that has anyone', () => {
		expect(firstPerson(day([0, 0, 3, 1]))).toBe('s2-0');
		expect(firstPerson(day([0, 0, 0, 0]))).toBeNull();
	});

	it('skips a lead the server says is worked for now (round 2, 24 Dec)', () => {
		const worked = { person_id: 'w', worked: true };
		const open = { person_id: 'o', worked: false };
		expect(firstPerson({ target: 5, sections: [{ total: 1, items: [worked] }, { total: 1, items: [open] }] })).toBe('o');
		expect(firstPerson({ target: 5, sections: [{ total: 1, items: [worked] }] })).toBeNull();
	});

	it("is short only when the server says so: it counts people, as the top-up does (round 7, 2.4)", () => {
		// 20 listed and 32 calls to 12 people: short by 18, though the calls fill the meter.
		const busy = { ...day([10, 5, 5, 0]), dials_today: 32, called_today: 12, short: true };
		expect(isShort(busy)).toBe(true);
		expect(isShort({ ...day([10, 5, 5, 30]), short: false })).toBe(false);
		// An answer without it never asks.
		expect(isShort(day([0, 0, 0, 0]))).toBe(false);
	});
});

describe('rows held for calling hours', () => {
	// 06:00 UTC on 23 Dec: 11:30 in India; the lead may be called from 09:00 UTC.
	const at = { day: '2026-12-23', now: Date.parse('2026-12-23T06:00:00Z') };
	const held = { person_id: 'a', calls_from: '2026-12-23T09:00:00Z' };
	const open = { person_id: 'b' };
	const day = { target: 5, sections: [{ total: 1, items: [held] }, { total: 1, items: [open] }] };

	it('are skipped by Start calling and Save and next', () => {
		expect(firstPerson(day, at)).toBe('b');
		expect(nextAfter(day, 'b', at)).toBeNull();
		expect(firstPerson({ target: 5, sections: [{ total: 1, items: [held] }] }, at)).toBeNull();
	});

	it('are held only while their action is a Call', () => {
		expect(isHeld(held, at)).toBe(true);
		// A reply is answered, and a due Email or WhatsApp is written, at any hour.
		expect(isHeld({ ...held, replied_on: 'whatsapp' }, at)).toBe(false);
		expect(isHeld({ ...held, replied_on: 'email' }, at)).toBe(false);
		expect(isHeld({ ...held, follow_up_on: '2026-12-23', follow_up_action: 'email' }, at)).toBe(false);
		expect(isHeld({ ...held, follow_up_on: '2026-12-22', follow_up_action: 'whatsapp' }, at)).toBe(false);
		// An Email not due yet: today's action is still a Call.
		expect(isHeld({ ...held, follow_up_on: '2026-12-24', follow_up_action: 'email' }, at)).toBe(true);
		expect(actionLabel({ follow_up_on: '2026-12-24', follow_up_action: 'email' }, at.day)).toBe('Call');
		const replied = { person_id: 'r', calls_from: held.calls_from, replied_on: 'email' };
		expect(firstPerson({ target: 5, sections: [{ total: 2, items: [held, replied] }] }, at)).toBe('r');
	});

	it('wake up once their calls_from has passed', () => {
		const later = { day: '2026-12-23', now: Date.parse('2026-12-23T09:00:01Z') };
		expect(isHeld(held, later)).toBe(false);
		expect(firstPerson(day, later)).toBe('a');
		expect(isHeld({ ...held, calls_from: 'not a time' }, at)).toBe(false);
	});

	it('wake at the first calls_from still to come', () => {
		const rows = [
			{ calls_from: '2026-12-23T11:00:00Z' },
			{ calls_from: '2026-12-23T09:00:00Z' },
			{ calls_from: '2026-12-23T08:00:00Z', done: true },
			{ calls_from: '2026-12-23T07:00:00Z', replied_on: 'email' },
			{ calls_from: null }
		];
		expect(nextWake(rows, at)).toBe('2026-12-23T09:00:00Z');
		expect(nextWake([{ calls_from: null }], at)).toBeNull();
	});

	it('say from when the next calls can start, in the rep\'s clock', () => {
		const now = new Date('2026-12-23T06:00:00Z');
		expect(heldLine('2026-12-23T09:00:00Z', 'Asia/Kolkata', now)).toBe('No one else can be called now. Next calls from 14:30 your time.');
		expect(heldLine('2026-12-23T09:00:00Z', 'Asia/Kolkata', now, true)).toBe('No one can be called now. Next calls from 14:30 your time.');
		expect(heldLine('2026-12-24T03:30:00Z', 'Asia/Kolkata', now)).toBe('No one else can be called now. Next calls from 09:00 tomorrow your time.');
	});

	it('say from when, apart from the reason', () => {
		expect(splitCalls('attempt 2 of 5 · calls from 14:30 your time')).toEqual({ rest: 'attempt 2 of 5', calls: 'calls from 14:30 your time' });
		expect(splitCalls('calls from 09:00 tomorrow your time')).toEqual({ rest: '', calls: 'calls from 09:00 tomorrow your time' });
		expect(rowDate('today · calls from 14:30 your time')).toBe('Today');
	});
});

describe('timed next actions (round 3)', () => {
	// 10:00 in India on 23 Dec; a call-back for 16:00 comes up at 15:50 (10:20 UTC).
	const at = { day: '2026-12-23', now: Date.parse('2026-12-23T04:30:00Z') };
	const up = '2026-12-23T10:20:00Z';
	const timed = { follow_up_on: '2026-12-23', follow_up_time: '16:00:00', calls_from: up };

	it('a timed Email or WhatsApp is held until it comes up, as a timed call is (sdr #9)', () => {
		expect(isHeld({ ...timed, follow_up_action: 'email' }, at)).toBe(true);
		expect(isHeld({ ...timed, follow_up_action: 'whatsapp' }, at)).toBe(true);
		expect(isHeld({ ...timed, follow_up_action: 'email' }, { ...at, now: Date.parse(up) })).toBe(false);
		// A reply is answered at once, and an Email with no time is written at any hour.
		expect(isHeld({ ...timed, replied_on: 'email' }, at)).toBe(false);
		expect(isHeld({ ...timed, follow_up_time: null, follow_up_action: 'email' }, at)).toBe(false);
	});

	it('Start calling skips a held timed row, at the moment it is given (tc #8)', () => {
		const held = { person_id: 'held', worked: false, ...timed, follow_up_action: 'email' };
		const open = { person_id: 'open', worked: false };
		const day = { target: 5, sections: [{ total: 1, items: [held] }, { total: 1, items: [open] }] };
		expect(firstPerson(day, at)).toBe('open');
		expect(firstPerson(day, { ...at, now: Date.parse(up) })).toBe('held');
		expect(nextWake([held], at)).toBe(up);
	});

	it('a held timed row says when it comes up, not "calls from" (ux #8)', () => {
		expect(splitCalls('16:00 · calls from 15:50 your time')).toEqual({ rest: '16:00', calls: 'comes up at 15:50' });
		expect(splitCalls('16:00 · calls from 09:00 tomorrow your time')).toEqual({ rest: '16:00', calls: 'comes up at 09:00 tomorrow' });
		// Any other row keeps the calling hours' words.
		expect(splitCalls('today · calls from 14:30 your time').calls).toBe('calls from 14:30 your time');
		expect(rowDate('16:00 · calls from 15:50 your time')).toBe('16:00');
		const line = rowDetail({ reason: '16:00 · calls from 15:50 your time · covering for Asha', local_time: '10:00', inside_hours: true, company_name: 'Lumen' }, 'Asia/Kolkata', new Date(at.now));
		expect(line).toContain('comes up at 15:50');
		expect(line).not.toContain('calls from');
	});
});

describe('the toast after an outcome logged by hand (round 3, sdr #5)', () => {
	const today = '2026-12-23';
	it('says when the lead is back on the list', () => {
		expect(backOnListText({ follow_up_on: '2026-12-24', follow_up_time: '09:00:00' }, today)).toBe('Back on your list Thursday at 09:00');
		expect(backOnListText({ follow_up_on: today, follow_up_time: '15:00' }, today)).toBe('Back on your list at 15:00');
		expect(backOnListText({ follow_up_on: today, follow_up_time: null }, today)).toBe('Back on your list today');
		expect(backOnListText({ follow_up_on: '2026-12-28', follow_up_time: null }, today)).toBe('Back on your list Monday');
		expect(backOnListText({ follow_up_on: '2027-01-05', follow_up_time: '10:30' }, today)).toBe('Back on your list Tue 5 Jan 2027 at 10:30');
	});
	it('says only that it is saved when there is no next action to come', () => {
		expect(backOnListText({ follow_up_on: null, follow_up_time: null }, today)).toBe('Outcome saved');
		expect(backOnListText({}, today)).toBe('Outcome saved');
		expect(backOnListText({ follow_up_on: '2026-12-20' }, today)).toBe('Outcome saved');
	});
});

describe('the calls meter counts calls, as the board and My numbers do (round 6, 2.2)', () => {
	it('reads the counted calls, and the people from an older server', () => {
		expect(callsMade({ dials_today: 30, called_today: 12 })).toBe(30);
		expect(callsMade({ called_today: 12 })).toBe(12);
		expect(callsMade({})).toBe(0);
	});

	it('says and draws 30 calls to 12 people as 30 of 50, the people apart in words', () => {
		const { body } = render(TodayHeader, { props: { called: 30, people: 12, target: 50 } });
		expect(body).toContain('Goal: 50 calls · 30 called');
		expect(body).toMatch(/aria-valuenow="30"/);
		expect(body).toMatch(/aria-valuetext="30 of 50 calls"/);
		expect(body).toMatch(/data-testid="today-people"[^>]*>12 people called</);
		// One call each: nothing more to say.
		expect(render(TodayHeader, { props: { called: 4, people: 4, target: 50 } }).body).not.toContain('today-people');
	});

	it('says the people only when they differ from the calls', () => {
		expect(peopleCalledLine(30, 12)).toBe('12 people called');
		expect(peopleCalledLine(2, 1)).toBe('1 person called');
		expect(peopleCalledLine(4, 4)).toBe('');
		expect(peopleCalledLine(0, 0)).toBe('');
		expect(peopleCalledLine(3, null)).toBe('');
	});

});

describe('the meter is drawn as progress (round 6, ui #4, ux #5)', () => {
	const css = (rel: string) => readFileSync(fileURLToPath(new URL(rel, import.meta.url)), 'utf8');
	const meter = css('../../ui/Meter.svelte');

	it('draws the meter in its own fixed box, and the header line wraps whole phrases (round 7, 2.5)', () => {
		const { body } = render(TodayHeader, { props: { called: 30, people: 12, target: 50, waiting: 14 } });
		// The meter sits in the .bar box, which sits in .goal, inside the .line row.
		const before = body.slice(0, body.indexOf('data-testid="today-bar"'));
		const opened = [...before.matchAll(/class="([^"]+)"/g)].map((m) => m[1].split(/\s+/)[0]);
		expect(opened.indexOf('line')).toBeGreaterThanOrEqual(0);
		expect(opened.indexOf('line')).toBeLessThan(opened.indexOf('goal'));
		expect(opened.indexOf('goal')).toBeLessThan(opened.indexOf('bar'));
		// The queue's count, the goal and "12 people called" are each one phrase of the row.
		for (const id of ['today-waiting', 'today-progress', 'today-people']) {
			expect(body).toMatch(new RegExp(`class="words[^"]*"[^>]*data-testid="${id}"`));
		}
	});

	it('has a square-ended fill with no 10 px blob, on an outlined track', () => {
		expect(meter).toMatch(/\.fill \{[^}]*border-radius: 0;/);
		expect(meter).not.toMatch(/min-width: 10px/);
		expect(meter).toMatch(/\.ui-meter \{[^}]*border: 1px solid/);
	});

	it('keeps its fill and tick in Windows contrast themes', () => {
		expect(meter).toMatch(/@media \(forced-colors: active\) \{\s*\.fill,\s*\.expected \{\s*forced-color-adjust: none;\s*background: CanvasText;/);
	});
});
