import { describe, expect, it } from 'vitest';
import { alertHref, alertLabel, alertLeads, alertMore, alertText, alertTone, alertKey } from './alerts';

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

describe('qualified leads whose calls go unanswered (sdr #1, 23 Dec)', () => {
	const anita = { person_id: 'p-1', name: 'Anita Rao', rep_id: 'r-1', rep_name: 'Ravi Rep' };
	const rohan = { person_id: 'p-2', name: 'Rohan Shah', rep_id: null, rep_name: null };

	it('tells the manager, and that the rep keeps them', () => {
		expect(alertText({ kind: 'qualified_unanswered', count: 2, calls: 5, leads: [anita, rohan] })).toBe('2 qualified leads have had their last 5 calls unanswered. Their reps keep them.');
		expect(alertText({ kind: 'qualified_unanswered', count: 1, calls: 5, leads: [anita] })).toBe('1 qualified lead has had its last 5 calls unanswered. Its rep keeps it.');
		expect(alertHref({ kind: 'qualified_unanswered', count: 1, calls: 5, leads: [anita] })).toBeNull();
		expect(alertTone({ kind: 'qualified_unanswered', count: 1, calls: 5, leads: [anita] })).toBe('quiet');
	});

	it('names each lead and whose it is, with a link to it (sdr #5)', () => {
		const a = { kind: 'qualified_unanswered' as const, count: 2, calls: 5, leads: [anita, rohan] };
		expect(alertLeads(a)).toEqual([
			{ href: '/sales/people/p-1', text: 'Anita Rao (Ravi Rep)' },
			{ href: '/sales/people/p-2', text: "Rohan Shah (nobody's)" }
		]);
		expect(alertMore(a)).toBe('');
		// An owner who is no longer a rep (round 3, ux #8): not "nobody's".
		const gone = { person_id: 'p-3', name: 'Mira Das', rep_id: 'r-9', rep_name: null };
		expect(alertLeads({ ...a, leads: [gone] })).toEqual([{ href: '/sales/people/p-3', text: 'Mira Das (former rep)' }]);
		// More than it names: the rest are counted.
		expect(alertMore({ ...a, count: 7 })).toBe('and 5 more');
		expect(alertLeads({ kind: 'parked_waiting', count: 2 })).toEqual([]);
		expect(alertMore({ kind: 'parked_waiting', count: 2 })).toBe('');
	});
});
