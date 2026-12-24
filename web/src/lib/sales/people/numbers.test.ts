import { describe, expect, it, vi } from 'vitest';
import { PEOPLE_MESSAGES, PHONE_MESSAGES } from './messages';
import { hiddenLine, numberEditItems, removeBody, zoneOptions } from './numbers';

// A person's numbers are added, corrected, removed and made main on the person page, and the
// time zone corrected (design §6.1, §7.2; review P3).

const phone = (is_main: boolean) => ({ id: 'ph1', e164: '+919876501234', is_main, valid: true });

describe('numbers we hide (the owner, 23 Dec)', () => {
	it('the_line_under_the_numbers_counts_them', () => {
		expect(hiddenLine(0)).toBe('');
		expect(hiddenLine(undefined)).toBe('');
		expect(hiddenLine(1)).toBe('1 office number hidden');
		expect(hiddenLine(2)).toBe('2 office numbers hidden');
	});

	it('removing_the_last_number_says_the_lead_closes', () => {
		const a = { id: 'a', e164: '+919876501234', is_main: true, valid: true };
		const b = { id: 'b', e164: '+919876501235', is_main: false, valid: true };
		const working = { lane: 'working' };
		expect(removeBody('a', [a], working)).toContain('closes as No number found');
		// A closed lead, or one in a meeting, stays as it is.
		expect(removeBody('a', [a], { lane: 'closed' })).toBe('Calls already made keep it.');
		expect(removeBody('a', [a], { lane: 'meeting' })).toBe('Calls already made keep it.');
		expect(removeBody('a', [a, b], working)).toBe('Another number becomes the main one.');
		expect(removeBody('b', [a, b], working)).toBe('Calls already made keep it.');
	});

	it('only_an_untouched_lead_closes_as_the_server_rules (round 2, 24 Dec)', () => {
		const a = { id: 'a', e164: '+919876501234', is_main: true, valid: true };
		// New, Fresh and No response close; a lead a rep moved on stays open.
		for (const status of ['UNKNOWN', 'FU', 'NR']) {
			expect(removeBody('a', [a], { lane: 'working', status })).toContain('closes as No number found');
		}
		for (const status of ['CB', 'MB', 'FP', 'DC', 'FOK']) {
			expect(removeBody('a', [a], { lane: 'working', status }), status).toBe('Calls already made keep it.');
		}
	});

	it('an_unknown_caller_or_a_lead_waiting_for_apollo_does_not_close', () => {
		const a = { id: 'a', e164: '+919876501234', is_main: true, valid: true };
		expect(removeBody('a', [a], { lane: 'working', unknownCaller: true })).toBe('Calls already made keep it.');
		expect(removeBody('a', [a], { lane: 'working', apolloNumber: 'waiting' })).toBe('Calls already made keep it.');
		expect(removeBody('a', [a], { lane: 'working', apolloNumber: 'none' })).toContain('closes as No number found');
	});
});

describe('editing a number', () => {
	it('another_number_can_be_made_main_corrected_or_removed', () => {
		const run = { makeMain: vi.fn(), correct: vi.fn(), remove: vi.fn() };
		const items = numberEditItems(phone(false), run);
		expect(items.map((i) => i.label)).toEqual(['Make main', 'Correct the number…', 'Remove the number…']);
		items[0].onselect?.();
		expect(run.makeMain).toHaveBeenCalledWith('ph1');
		expect(items[2].danger).toBe(true);
	});

	it('the_main_number_is_not_offered_make_main', () => {
		const items = numberEditItems(phone(true), { makeMain: vi.fn(), correct: vi.fn(), remove: vi.fn() });
		expect(items.map((i) => i.label)).toEqual(['Correct the number…', 'Remove the number…']);
	});

	it('refusals_are_in_words', () => {
		expect(PEOPLE_MESSAGES.phone_exists).toBe('This number is already on this lead.');
		expect(PEOPLE_MESSAGES.invalid_phone).toBe('Enter a phone number.');
	});

	it('a_number_held_elsewhere_is_refused_in_words_about_the_number', () => {
		// Review S1: adding or correcting a number runs the same check as creating a person.
		expect(PHONE_MESSAGES.duplicate).toBe('Another of your leads has this number. Open them instead.');
		expect(PHONE_MESSAGES.with_sales_team).toBe('This number is already with the sales team. Ask the sales manager.');
		expect(PHONE_MESSAGES.phone_exists).toBe(PEOPLE_MESSAGES.phone_exists);
	});
});

describe('the time zone', () => {
	it('offers_the_zone_names_with_the_current_one_and_india', () => {
		const opts = zoneOptions('Europe/London');
		expect(opts.find((o) => o.value === 'Europe/London')?.label).toBe('Europe/London');
		expect(opts.some((o) => o.value === 'Asia/Kolkata')).toBe(true);
		// A zone the browser does not list is still shown, so the field never looks empty.
		expect(zoneOptions('Asia/Calcutta').some((o) => o.value === 'Asia/Kolkata')).toBe(true);
		expect(zoneOptions(null).length).toBeGreaterThan(1);
	});
});
