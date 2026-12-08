import { describe, expect, it } from 'vitest';
import { salesLinks } from './nav';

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
	it('a_rep_sees_the_four', () => {
		expect(names(salesLinks(rep, '/sales/today'))).toEqual(['Today', 'Inbox', 'People', 'Companies']);
	});

	it('the_lead_also_sees_team_numbers_imports_parked_settings_in_order', () => {
		expect(names(salesLinks(lead, '/sales/today'))).toEqual([
			'Today',
			'Inbox',
			'People',
			'Companies',
			'Team',
			'Numbers',
			'Imports',
			'Parked',
			'Settings'
		]);
	});

	it('each_tab_follows_its_own_capability', () => {
		const numbersOnly = { sales_caps: ['sales.use', 'sales.numbers'] };
		expect(names(salesLinks(numbersOnly, '/sales/team'))).toEqual(['Today', 'Inbox', 'People', 'Companies', 'Team', 'Numbers']);
		expect(salesLinks({ sales_caps: [] }, '/sales/today')).toEqual([]);
	});

	it('the_current_tab_includes_the_pages_below_it', () => {
		const current = (path: string) => names(salesLinks(lead, path).filter((l) => l.current));
		expect(current('/sales/people/abc')).toEqual(['People']);
		expect(current('/sales/companies')).toEqual(['Companies']);
		expect(current('/sales/settings')).toEqual(['Settings']);
		expect(current('/sales')).toEqual([]);
	});
});
