import { describe, expect, it } from 'vitest';
import { actionLabel, firstPerson, headerLine, heldLine, isHeld, isShort, nextAfter, nextWake, rowDate, splitCalls, viewingLine } from './today';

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

	it('is short when fewer people are listed than the target', () => {
		expect(isShort(day([10, 5, 5, 20]))).toBe(true);
		expect(isShort(day([10, 5, 5, 30]))).toBe(false);
	});

	it('leaves out the leads with no next step, as the server does (audit 23 Dec)', () => {
		expect(isShort({ ...day([10, 5, 5, 30]), no_next_step: 4 })).toBe(true);
		expect(isShort({ ...day([10, 5, 5, 30]), no_next_step: 0 })).toBe(false);
	});

	it('counts the people already called today towards the target (review C2)', () => {
		// 30 called, 20 still listed: the day is full; asking again would only give nobody.
		expect(isShort({ ...day([10, 5, 5, 0]), called_today: 30 })).toBe(false);
		expect(isShort({ ...day([10, 5, 5, 0]), called_today: 29 })).toBe(true);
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
