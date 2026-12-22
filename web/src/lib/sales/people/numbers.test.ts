import { describe, expect, it, vi } from 'vitest';
import { PEOPLE_MESSAGES, PHONE_MESSAGES } from './messages';
import { numberEditItems, zoneOptions } from './numbers';

// A person's numbers are added, corrected, removed and made main on the person page, and the
// time zone corrected (design §6.1, §7.2; review P3).

const phone = (is_main: boolean) => ({ id: 'ph1', e164: '+919876501234', is_main, valid: true });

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
