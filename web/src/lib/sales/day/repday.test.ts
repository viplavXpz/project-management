import { describe, expect, it } from 'vitest';
import {
	countryChoices,
	daySavedText,
	daysText,
	outsideText,
	keepCountries,
	listsInMarket,
	marketChoice,
	marketProblem,
	parseCountries,
	repLine,
	switchMarket,
	takenOutText
} from './repday';

describe('a rep day in words', () => {
	it('says a run of days as a range', () => {
		expect(daysText([1, 2, 3, 4, 5])).toBe('Mon to Fri');
		expect(daysText([6, 1, 2, 3, 4, 5])).toBe('Mon to Sat');
		expect(daysText([1, 3, 5])).toBe('Mon, Wed, Fri');
		expect(daysText([])).toBe('No working days');
	});

	it('reads countries typed by a person', () => {
		expect(parseCountries('in, ae  us;x')).toEqual(['IN', 'AE']);
		expect(parseCountries('')).toEqual([]);
	});

	it('sums up a rep', () => {
		expect(
			repLine({
				day: { target: 40, working_days: [1, 2, 3, 4, 5], time_zone: 'Asia/Dubai' },
				takes: { countries: ['AE'], segments: [], list_ids: [] }
			})
		).toBe('40 a day · Mon to Fri · Asia/Dubai · takes AE');
	});
});

describe('the countries a rep can take', () => {
	it('lists countries by name with the code as the hint', () => {
		const all = countryChoices();
		expect(all.find((c) => c.value === 'IN')).toEqual({ value: 'IN', label: 'India', hint: 'IN' });
		expect(all.length).toBeGreaterThan(240);
		const labels = all.map((c) => c.label);
		expect(labels).toEqual([...labels].sort((a, b) => a.localeCompare(b)));
	});

	it('finds a country by the short name people type', () => {
		const hint = (code: string) => countryChoices().find((c) => c.value === code)?.hint;
		expect(hint('GB')).toBe('GB · UK');
		expect(hint('AE')).toBe('AE · UAE');
		expect(hint('US')).toBe('US · USA');
	});

	it('keeps a saved code that is not in the list', () => {
		expect(countryChoices(['qq']).some((c) => c.value === 'QQ')).toBe(true);
	});
});

describe('saved country codes', () => {
	it('lists each code once, whatever case it was saved in', () => {
		const all = countryChoices(['ae', 'AE', 'in', 'ZZ']);
		const values = all.map((c) => c.value);
		expect(new Set(values).size).toBe(values.length);
		expect(values).toContain('ZZ');
		expect(all.every((c) => /^[A-Z]{2}$/.test(c.value) && c.label.length > 0)).toBe(true);
		// Saved codes add nothing when they are known.
		expect(countryChoices(['gb', 'us', 'XK']).length).toBe(countryChoices().length);
	});

	it('hints only the code where there is no other short name', () => {
		expect(countryChoices().find((c) => c.value === 'IN')?.hint).toBe('IN');
	});
});

describe("a rep's market in the day dialog", () => {
	it('starts on the saved market; none only for the sales manager and Admins', () => {
		expect(marketChoice({ market: 'international', is_lead: false })).toBe('international');
		expect(marketChoice({ market: null, is_lead: false })).toBe('');
		expect(marketChoice({ market: null, is_lead: true })).toBe('none');
	});

	it('asks an SDR for a market', () => {
		expect(marketProblem('', false)).toBe("Choose the SDR's market.");
		expect(marketProblem('none', false)).toBe("Choose the SDR's market.");
		expect(marketProblem('none', true)).toBe('');
		expect(marketProblem('india', false)).toBe('');
	});

	it('drops the countries that no longer fit', () => {
		expect(keepCountries('india', ['IN', 'GB'])).toEqual(['IN']);
		expect(keepCountries('international', ['IN', 'GB'])).toEqual(['GB']);
		expect(keepCountries('none', ['IN', 'GB'])).toEqual(['IN', 'GB']);
	});

	it('says how many fresh leads went back to the old pool', () => {
		expect(daySavedText('Rina Rep', 'india', 3)).toBe("Rina Rep's day saved. 3 fresh leads went back to the India pool.");
		expect(daySavedText('Rina Rep', 'international', 1)).toBe("Rina Rep's day saved. 1 fresh lead went back to the International pool.");
		expect(daySavedText('Rina Rep', 'india', 0)).toBe("Rina Rep's day saved");
	});
});

describe('Lead preferences outside the market', () => {
	it('saved ones are kept as they were, and said', () => {
		expect(outsideText(['United Arab Emirates'], [], 'india')).toBe("United Arab Emirates is outside India: kept as it was. Remove it if it's no longer needed.");
		expect(outsideText(['India', 'Nepal'], [], 'international')).toBe("India and Nepal are outside International: kept as they were. Remove them if they're no longer needed.");
		// A list has no control in the dialog: only said to be kept.
		expect(outsideText([], ['Cold list'], 'international')).toBe('The list Cold list is outside International: kept as it was.');
		expect(outsideText([], [], 'india')).toBe('');
		expect(outsideText(['A'], [], 'none')).toBe('');
	});

	it('untick the old market\'s countries when the market changes, and say what was taken out', () => {
		expect(switchMarket('india', 'international', ['IN'], ['IN'])).toEqual({ countries: [], removed: ['IN'] });
		expect(switchMarket('india', 'international', ['IN'], ['IN', 'GB'])).toEqual({ countries: ['GB'], removed: ['IN'] });
		// Back on the saved market, the saved ones come back.
		expect(switchMarket('india', 'india', ['IN', 'AE'], [])).toEqual({ countries: ['IN', 'AE'], removed: [] });
		expect(switchMarket('india', 'none', ['IN'], ['IN'])).toEqual({ countries: ['IN'], removed: [] });
		expect(takenOutText(['India', 'Hot list'], 'international')).toBe('Taken out of Lead preferences, outside International: India and Hot list.');
		expect(takenOutText([], 'international')).toBe('');
	});

	it('drop the lists of the other market, and keep a list that cannot be read', () => {
		const lists = [
			{ id: 'l1', name: 'Hot list', market: 'india' as const },
			{ id: 'l2', name: 'UK fetch', market: 'international' as const }
		];
		expect(listsInMarket('india', ['l1', 'l2', 'gone'], lists)).toEqual({ kept: ['l1', 'gone'], dropped: ['UK fetch'] });
		expect(listsInMarket('international', ['l1'], lists)).toEqual({ kept: [], dropped: ['Hot list'] });
		expect(listsInMarket('', ['l1', 'l2'], lists)).toEqual({ kept: ['l1', 'l2'], dropped: [] });
	});
});
