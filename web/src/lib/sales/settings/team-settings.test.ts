import { describe, expect, it } from 'vitest';
import { roleLine, takesLeadsError } from './team-settings';

describe('team settings words', () => {
	it('shows_the_one_role_by_name', () => {
		expect(roleLine({ role_name: 'Sales rep' })).toBe('Sales rep');
		expect(roleLine({ role_name: null })).toBe('No role');
	});
	it('says_where_to_move_leads_first', () => {
		expect(takesLeadsError('move_leads_first')).toBe('Move their leads first, on the Team board (the row menu, Move their leads to…).');
		expect(takesLeadsError('other')).toBe('Not saved. Try again.');
	});
});

import { closerLine, splitTeam, takesLine } from './team-settings';
describe('the sales team and the others (screen review 11, Team)', () => {
	it('puts_sales_roles_and_leads_taking_admins_in_the_sales_team', () => {
		const a = { role_area: 'sales' };
		const b = { role_area: 'studio', takes_leads: true };
		const c = { role_area: 'studio', takes_leads: false };
		const d = { role_area: 'studio' };
		expect(splitTeam([a, b, c, d])).toEqual({ sales: [a, b], others: [c, d] });
		expect(takesLine(a)).toBe('Takes leads (by role)');
		expect(takesLine(b)).toBe('');
		expect(closerLine(null, null)).toBe('Closer after a meeting: India: nobody · International: nobody');
		expect(closerLine('Devyani', 'Tom')).toBe('Closer after a meeting: India: Devyani · International: Tom');
	});
});
