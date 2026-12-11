import { describe, expect, it } from 'vitest';
import { roleLine, takesLeadsError } from './team-settings';

describe('team settings words', () => {
	it('shows_the_one_role_by_name', () => {
		expect(roleLine({ role_name: 'Sales rep' })).toBe('Sales rep');
		expect(roleLine({ role_name: null })).toBe('No role');
	});
	it('says_where_to_move_leads_first', () => {
		expect(takesLeadsError('move_leads_first')).toBe('Move their leads first, on the Team page (the row menu, Move their leads to…).');
		expect(takesLeadsError('other')).toBe('Not saved. Try again.');
	});
});
