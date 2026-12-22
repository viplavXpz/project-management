import { describe, expect, it } from 'vitest';
import { marketChangedText, takerOptions } from './market-change';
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
});

describe('the lead’s zone', () => {
	it('is the stored one, else the country’s main zone, else unknown', () => {
		expect(leadZone('Europe/Paris', 'GB')).toBe('Europe/Paris');
		expect(leadZone(null, 'gb')).toBe('Europe/London');
		expect(leadZone(null, null)).toBeNull();
	});
});
