import { describe, expect, it } from 'vitest';
import { roleConfirm } from './team';

describe('giving a sales role', () => {
	it('giving_sales_lead_says_it_sees_everything', () => {
		const ask = roleConfirm('Asha', 'sales_rep', 'sales_lead');
		expect(ask?.title).toBe('Make Asha Sales lead?');
		expect(ask?.body).toContain('every sales record');
		expect(ask?.confirmLabel).toBe('Make Sales lead');
	});

	it('giving_sales_rep_and_taking_a_role_away_are_asked_too', () => {
		expect(roleConfirm('Asha', '', 'sales_rep')?.confirmLabel).toBe('Make Sales rep');
		const away = roleConfirm('Asha', 'sales_rep', '');
		expect(away?.title).toBe('Take away Asha’s sales role?');
		expect(away?.confirmLabel).toBe('Take it away');
	});

	it('the_same_role_asks_nothing', () => {
		expect(roleConfirm('Asha', 'sales_rep', 'sales_rep')).toBeNull();
		expect(roleConfirm('Asha', '', '')).toBeNull();
	});
});
