import { describe, expect, it } from 'vitest';
import { PEOPLE_MESSAGES } from '../people/messages';
import { ONBOARD_TEXT, parkedCloseChoice, statusChoice } from './onboard';

// "Company onboarded" is reached only by onboarding the company (design §11; review P4).

describe('choosing Company onboarded', () => {
	it('the_status_picker_opens_onboarding_for_the_company', () => {
		expect(statusChoice('CO', 'c1')).toBe('onboard');
		expect(statusChoice('CO', null)).toBe('no_company');
		expect(statusChoice('CB', null)).toBe('status');
		expect(statusChoice('NI', 'c1')).toBe('status');
	});

	it('parked_close_as_onboards_one_lead_at_a_time', () => {
		expect(parkedCloseChoice('CO', 1)).toBe('onboard');
		expect(parkedCloseChoice('CO', 3)).toBe('one_at_a_time');
		expect(parkedCloseChoice('NI', 3)).toBe('close');
	});

	it('says_what_to_do_in_words', () => {
		expect(ONBOARD_TEXT.no_company).toBe('Add a company first. Company onboarded is set by onboarding the company.');
		expect(ONBOARD_TEXT.one_at_a_time).toBe('Onboard one company at a time: select one lead.');
		// The server's refusal of a plain change to CO.
		expect(PEOPLE_MESSAGES.onboard_instead).toBe('Use Mark onboarded on the company: it makes the client and the project.');
	});
});
