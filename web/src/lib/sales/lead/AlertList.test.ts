import { describe, expect, it } from 'vitest';
import { alertHref, alertLabel, alertText, alertTone, alertKey } from './alerts';

describe('the alert sentences', () => {
	it('says how long fresh leads last', () => {
		expect(alertText({ kind: 'fresh_leads_low', days_left: 4, left: 310 })).toBe('Fresh leads will run out in about 4 days (310 left).');
		expect(alertText({ kind: 'fresh_leads_low', days_left: 1, left: 90 })).toBe('Fresh leads will run out in about 1 day (90 left).');
		expect(alertText({ kind: 'fresh_leads_low', days_left: 0, left: 12 })).toBe('Fresh leads will run out today (12 left).');
		expect(alertText({ kind: 'fresh_leads_low', days_left: 0, left: 0 })).toBe('There are no fresh leads left.');
	});

	it('names the market whose pool runs low', () => {
		expect(alertText({ kind: 'fresh_leads_low', days_left: 2, left: 40, market: 'international' })).toBe('Fresh International leads will run out in about 2 days (40 left).');
		expect(alertText({ kind: 'fresh_leads_low', days_left: 0, left: 0, market: 'india' })).toBe('There are no fresh India leads left.');
	});

	it('counts parked leads, singular and plural', () => {
		expect(alertText({ kind: 'parked_waiting', count: 46 })).toBe('46 leads are parked and waiting for review.');
		expect(alertText({ kind: 'parked_waiting', count: 1 })).toBe('1 lead is parked and waiting for review.');
	});

	it('names the number rating in lower case', () => {
		expect(alertText({ kind: 'number_rating_dropped', rating: 'RED' })).toBe("The WhatsApp number's quality rating is now red.");
		expect(alertText({ kind: 'number_rating_dropped', rating: 'YELLOW' })).toBe("The WhatsApp number's quality rating is now yellow.");
	});

	it('links the parked list and the imports, and nothing else', () => {
		expect(alertHref({ kind: 'parked_waiting', count: 2 })).toBe('/sales/parked');
		expect(alertHref({ kind: 'fresh_leads_low', days_left: 1, left: 1 })).toBe('/sales/imports');
		expect(alertHref({ kind: 'number_rating_dropped', rating: 'RED' })).toBeNull();
	});
});

describe('the alert buttons and tone (screen review 09, Team 2)', () => {
	it('says_where_each_button_goes', () => {
		expect(alertLabel({ kind: 'fresh_leads_low', days_left: 1, left: 1 })).toBe('Add leads');
		expect(alertLabel({ kind: 'parked_waiting', count: 2 })).toBe('Review parked leads');
	});
	it('makes_running_out_of_leads_the_loud_one', () => {
		expect(alertTone({ kind: 'fresh_leads_low', days_left: 1, left: 1 })).toBe('warn');
		expect(alertTone({ kind: 'parked_waiting', count: 2 })).toBe('quiet');
	});
});

describe('the alert keys', () => {
	it('tell apart the pool alerts of each market', () => {
		const india = alertKey({ kind: 'fresh_leads_low', days_left: 1, left: 9, market: 'india' });
		const abroad = alertKey({ kind: 'fresh_leads_low', days_left: 0, left: 0, market: 'international' });
		expect(india).not.toBe(abroad);
		expect(alertKey({ kind: 'parked_waiting', count: 2 })).toBe('parked_waiting');
	});
});
