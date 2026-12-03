import { describe, expect, it } from 'vitest';
import { urgencyCost, urgencyWords, type Urgency } from './urgency';

const u = (over: Partial<Urgency>): Urgency => ({ day: 3, total: 6, left: 3, late: 0, state: 'on_time', ...over });
const TODAY = '2026-12-03';

describe('the words of the bar', () => {
	it('says the day and what is left', () => {
		expect(urgencyWords(u({}))).toBe('Day 3 of 6, 3 working days left');
		expect(urgencyWords(u({ day: 5, left: 1 }))).toBe('Day 5 of 6, 1 working day left');
	});
	it('says the last day with its time', () => {
		expect(urgencyWords(u({ day: 6, left: 0, state: 'last_day' }))).toBe('Last day, until 18:00 IST');
	});
	it('says how late, in the singular too', () => {
		expect(urgencyWords(u({ day: 6, left: 0, late: 2, state: 'late' }))).toBe('2 working days late');
		expect(urgencyWords(u({ day: 6, left: 0, late: 1, state: 'late' }))).toBe('1 working day late');
	});
	it('never says "0 working days left"', () => {
		expect(urgencyWords(u({ day: 1, total: 1, left: 0 }))).toBe('Last day, until 18:00 IST');
	});
});

describe('the cost, said once', () => {
	const delivery_on = '2026-12-22';
	it('names the delivery on the last day', () => {
		expect(urgencyCost(u({ left: 0, state: 'last_day', delivery_on }), TODAY)).toBe('After today your delivery of Tue 22 Dec may move.');
	});
	it('names the delay when late, singular too', () => {
		expect(urgencyCost(u({ left: 0, late: 2, state: 'late', delivery_on }), TODAY)).toBe('Your delivery of Tue 22 Dec may move by 2 working days.');
		expect(urgencyCost(u({ left: 0, late: 1, state: 'late', delivery_on }), TODAY)).toBe('Your delivery of Tue 22 Dec may move by 1 working day.');
	});
	it('says nothing without an agreed date, or while there is time', () => {
		expect(urgencyCost(u({ left: 0, late: 2, state: 'late' }), TODAY)).toBe('');
		expect(urgencyCost(u({ delivery_on }), TODAY)).toBe('');
	});
});
