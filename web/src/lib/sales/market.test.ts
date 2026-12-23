import { describe, expect, it } from 'vitest';
import {
	callingHoursWarning,
	countriesFor,
	dialText,
	inBrowserCountries,
	insideCallingHours,
	marketLabel,
	marketOfCountry,
	marketOfPhone,
	ownerOptions,
	needsMarketConfirm,
	otherMarketQuestion,
	repWithMarket,
	repsForMarket,
	teamReportText,
	templateMarketLabel
} from './market';

describe('markets', () => {
	it('names the markets', () => {
		expect(marketLabel('india')).toBe('India');
		expect(marketLabel('international')).toBe('International');
		expect(marketLabel(null)).toBe('No market');
		expect(templateMarketLabel('both')).toBe('Both');
	});

	it('reads a market from a country or a number', () => {
		expect(marketOfCountry('in')).toBe('india');
		expect(marketOfCountry('GB')).toBe('international');
		expect(marketOfPhone('+919800000001')).toBe('india');
		expect(marketOfPhone('+447400123456')).toBe('international');
	});

	it('offers an India SDR only India, and an International SDR every other country', () => {
		const choices = [{ value: 'IN' }, { value: 'GB' }, { value: 'AE' }];
		expect(countriesFor('india', choices).map((c) => c.value)).toEqual(['IN']);
		expect(countriesFor('international', choices).map((c) => c.value)).toEqual(['GB', 'AE']);
		expect(countriesFor(null, choices)).toHaveLength(3);
	});

	it('puts the lead market SDRs first and asks before the other market', () => {
		const reps = [
			{ user_id: '1', name: 'Simran', market: 'india' as const },
			{ user_id: '2', name: 'Lata', is_lead: true },
			{ user_id: '3', name: 'Tom', market: 'international' as const }
		];
		expect(repsForMarket(reps, 'international').map((r) => r.name)).toEqual(['Tom', 'Lata', 'Simran']);
		expect(repWithMarket(reps[0])).toBe('Simran · India');
		expect(repWithMarket(reps[1])).toBe('Lata');
		expect(needsMarketConfirm(reps[0], 'international')).toBe(true);
		expect(needsMarketConfirm(reps[2], 'international')).toBe(false);
		expect(needsMarketConfirm(reps[1], 'international')).toBe(false);
		expect(otherMarketQuestion(reps[0], 'international')).toBe(
			'This lead is International. Give it to Simran (India)?'
		);
	});

	it('calls in the browser only the countries switched on', () => {
		expect(inBrowserCountries('+919800000001', ['+91'])).toBe(true);
		expect(inBrowserCountries('+447400123456', ['+91'])).toBe(false);
		expect(inBrowserCountries('+447400123456', ['+91', '44'])).toBe(true);
		expect(dialText('+447400123456')).toBe('+44 7400 123 456');
		expect(dialText('+919800000001')).toBe('+919800000001');
	});

	it('knows calling hours, 9:00 to 19:00 the lead time', () => {
		expect(insideCallingHours('09:00')).toBe(true);
		expect(insideCallingHours('18:59')).toBe(true);
		expect(insideCallingHours('19:00')).toBe(false);
		expect(insideCallingHours('04:30')).toBe(false);
		expect(insideCallingHours(null)).toBe(true);
		expect(callingHoursWarning('Tom', '04:30')).toBe('It is 04:30 for Tom. Call anyway?');
	});

	it('writes the team report with a section per market and a total', () => {
		const text = teamReportText(
			'23 Dec',
			[
				{
					label: 'India',
					rows: [{ label: 'Ravi', dials: 3, pickups: 1, meetings: 0 }],
					totals: { dials: 3, pickups: 1, meetings: 0 }
				},
				{
					label: 'International',
					rows: [{ label: 'Rina', dials: 2, pickups: 0, meetings: 1 }],
					totals: { dials: 2, pickups: 0, meetings: 1 }
				}
			],
			{ dials: 5, pickups: 1, meetings: 1 }
		);
		expect(text).toBe(
			[
				'23 Dec Team report:',
				'',
				'India',
				'Ravi: 3 calls, 1 answered, 0 meetings',
				'India total: 3 calls, 1 answered, 0 meetings',
				'',
				'International',
				'Rina: 2 calls, 0 answered, 1 meeting',
				'International total: 2 calls, 0 answered, 1 meeting',
				'',
				'Total: 5 calls, 1 answered, 1 meeting'
			].join('\n')
		);
	});
});

describe('the SDR pickers of Leads', () => {
	const reps = [
		{ user_id: 'u1', name: 'Ravi Rep', market: 'india' as const },
		{ user_id: 'u2', name: 'Rina Rep', market: 'international' as const },
		{ user_id: 'u3', name: 'Lena Lead', market: null, is_lead: true }
	];
	const options = [
		{ value: 'u3', label: 'Lena Lead' },
		{ value: 'u1', label: 'Ravi Rep' },
		{ value: 'u2', label: 'Rina Rep' },
		{ value: 'u9', label: 'Someone' }
	];

	it('label each SDR with their market, in the order given', () => {
		expect(ownerOptions(options, reps).map((o) => o.label)).toEqual(['Lena Lead', 'Ravi Rep · India', 'Rina Rep · International', 'Someone']);
	});

	it("for one lead list its market's SDRs first, then the sales manager, then the other market", () => {
		expect(ownerOptions(options, reps, 'international').map((o) => o.value)).toEqual(['u2', 'u3', 'u9', 'u1']);
		expect(ownerOptions(options, reps, 'india').map((o) => o.value)).toEqual(['u1', 'u3', 'u9', 'u2']);
	});

	it('show the plain names when the SDRs cannot be read', () => {
		expect(ownerOptions(options, [], 'india')).toEqual(options);
	});
});

describe('an SDR with no market yet', () => {
	const mo = { user_id: 'u5', name: 'Mo Rep', market: null, is_lead: false };
	it('is named so, listed last, and giving them a lead asks first', () => {
		expect(repWithMarket(mo)).toBe('Mo Rep · no market yet');
		expect(repWithMarket({ ...mo, is_lead: true })).toBe('Mo Rep');
		expect(repsForMarket([mo, { user_id: 'u1', name: 'Ravi', market: 'india' as const, is_lead: false }, { user_id: 'u3', name: 'Lena', market: null, is_lead: true }], 'india').map((r) => r.user_id)).toEqual(['u1', 'u3', 'u5']);
		expect(needsMarketConfirm(mo, 'india')).toBe(true);
		expect(otherMarketQuestion(mo, 'india')).toBe('This lead is India. Give it to Mo Rep (no market yet)?');
	});
});
