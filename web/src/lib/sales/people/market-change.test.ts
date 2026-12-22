import { describe, expect, it } from 'vitest';
import { marketChangedText, outcomeText, takerOptions } from './market-change';
import { leadZone } from './local-time';

const reps = [
	{ user_id: 'a', name: 'Asha', market: 'india' as const },
	{ user_id: 'r', name: 'Rina', market: 'international' as const },
	{ user_id: 'm', name: 'Meera', market: null, is_lead: true }
];

describe('change market', () => {
	it('offers the new market’s SDRs, then the sales manager', () => {
		expect(takerOptions(reps, 'international').map((o) => o.value)).toEqual(['r', 'm']);
	});

	it('says what happened', () => {
		expect(marketChangedText('to_pool', 'international', null)).toBe('Back in the International fresh pool');
		expect(marketChangedText('given', 'international', 'Rina Rep')).toBe('Given to Rina Rep');
		expect(marketChangedText('stays', 'india', null)).toBe('Market changed');
	});

	it('says what will happen before it changes', () => {
		expect(outcomeText('to_pool', 'india', 'international')).toBe('Never called: it goes back to the International fresh pool.');
		expect(outcomeText('ask_who', 'india', 'international')).toBe('Worked by an SDR of India: choose who in International takes it.');
		expect(outcomeText('stays', 'india', 'international')).toBe('Worked: it stays with its SDR.');
		expect(outcomeText('unchanged', 'india', 'india')).toBe('It is India already.');
		expect(outcomeText('something new', 'india', 'international')).toBe('');
	});
});

describe('the lead’s zone', () => {
	it('is the stored one, else the country’s main zone, else unknown', () => {
		expect(leadZone('Europe/Paris', 'GB')).toBe('Europe/Paris');
		expect(leadZone(null, 'gb')).toBe('Europe/London');
		expect(leadZone(null, null)).toBeNull();
	});
});
