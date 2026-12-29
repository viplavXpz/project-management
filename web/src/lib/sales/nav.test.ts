import { describe, expect, it } from 'vitest';
import { salesLinks, seesTeamNumbers } from './nav';

const names = (l: { label: string }[]) => l.map((x) => x.label);
const rep = { sales_caps: ['sales.use'] };
const lead = {
	sales_caps: [
		'sales.use',
		'sales.see_all',
		'sales.assign',
		'sales.import',
		'sales.settings',
		'sales.numbers',
		'sales.recordings_all',
		'sales.calling_admin'
	]
};

describe('the sales tabs', () => {
	it('a_rep_sees_the_four_and_their_own_numbers', () => {
		expect(names(salesLinks(rep, '/sales/today'))).toEqual(['Today', 'Inbox', 'Leads', 'Companies', 'Numbers']);
	});

	it('the_lead_also_sees_team_numbers_imports_parked_settings_in_order', () => {
		expect(names(salesLinks(lead, '/sales/today'))).toEqual([
			'Today',
			'Inbox',
			'Leads',
			'Companies',
			'Team board',
			'Numbers',
			'Sent emails',
			'Imports',
			'Parked',
			'Settings'
		]);
	});

	it('each_tab_follows_its_own_capability', () => {
		// Team follows the board API (`sales.see_all`), not `sales.numbers`.
		const numbersOnly = { sales_caps: ['sales.use', 'sales.numbers'] };
		expect(names(salesLinks(numbersOnly, '/sales/numbers'))).toEqual(['Today', 'Inbox', 'Leads', 'Companies', 'Numbers']);
		const seeAll = { sales_caps: ['sales.use', 'sales.see_all'] };
		expect(names(salesLinks(seeAll, '/sales/team'))).toEqual(['Today', 'Inbox', 'Leads', 'Companies', 'Team board', 'Numbers', 'Sent emails']);
		expect(salesLinks({ sales_caps: [] }, '/sales/today')).toEqual([]);
	});

	it('the_current_tab_includes_the_pages_below_it', () => {
		const current = (path: string) => names(salesLinks(lead, path).filter((l) => l.current));
		expect(current('/sales/people/abc')).toEqual(['Leads']);
		expect(current('/sales/companies')).toEqual(['Companies']);
		expect(current('/settings/sales')).toEqual(['Settings']);
		expect(current('/sales')).toEqual([]);
	});

	it('team_numbers_follow_the_api_numbers_or_see_all', () => {
		expect(seesTeamNumbers(rep)).toBe(false);
		expect(seesTeamNumbers({ sales_caps: ['sales.use', 'sales.numbers'] })).toBe(true);
		expect(seesTeamNumbers({ sales_caps: ['sales.use', 'sales.see_all'] })).toBe(true);
		expect(seesTeamNumbers({})).toBe(false);
	});
});
