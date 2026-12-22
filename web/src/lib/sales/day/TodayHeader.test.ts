import { describe, expect, it } from 'vitest';
import { firstPerson, headerLine, isShort, nextAfter, rowDate, splitCalls, viewingLine } from './today';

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

	it('is short when fewer people are listed than the target', () => {
		expect(isShort(day([10, 5, 5, 20]))).toBe(true);
		expect(isShort(day([10, 5, 5, 30]))).toBe(false);
	});

	it('counts the people already called today towards the target (review C2)', () => {
		// 30 called, 20 still listed: the day is full; asking again would only give nobody.
		expect(isShort({ ...day([10, 5, 5, 0]), called_today: 30 })).toBe(false);
		expect(isShort({ ...day([10, 5, 5, 0]), called_today: 29 })).toBe(true);
	});
});

describe('rows held for calling hours', () => {
	const held = { person_id: 'a', calls_from: '2026-12-23T09:00:00Z' };
	const open = { person_id: 'b' };
	const day = { target: 5, sections: [{ total: 1, items: [held] }, { total: 1, items: [open] }] };

	it('are skipped by Start calling and Save and next', () => {
		expect(firstPerson(day)).toBe('b');
		expect(nextAfter(day, 'b')).toBeNull();
		expect(firstPerson({ target: 5, sections: [{ total: 1, items: [held] }] })).toBeNull();
	});

	it('say from when, apart from the reason', () => {
		expect(splitCalls('attempt 2 of 5 · calls from 14:30 your time')).toEqual({ rest: 'attempt 2 of 5', calls: 'calls from 14:30 your time' });
		expect(splitCalls('calls from 09:00 tomorrow your time')).toEqual({ rest: '', calls: 'calls from 09:00 tomorrow your time' });
		expect(rowDate('today · calls from 14:30 your time')).toBe('Today');
	});
});
