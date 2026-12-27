import { describe, expect, it } from 'vitest';
import { changesPlan, leadOnlyText } from './plan-lead';

describe('who changes the plan the client has (B23)', () => {
	const rename = { what: 'edit' as const, shown: true };
	const added = { what: 'add' as const, shown: true, joins: true };
	it('a_colleague_is_told_to_ask_the_lead_and_the_lead_is_not', () => {
		expect(leadOnlyText('sent', rename, { leads: false, lead: 'Ari' })).toBe('Ask Ari: this changes the plan the client has, so only they can save it.');
		expect(leadOnlyText('confirmed', added, { leads: false })).toContain('Ask the project’s Lead');
		expect(leadOnlyText('sent', rename, { leads: true, lead: 'Ari' })).toBe('');
	});
	it('what_leaves_the_clients_plan_alone_stays_the_teams', () => {
		// A draft plan, an internal step, or a confirmed plan nobody joins or leaves.
		expect(leadOnlyText('draft', rename, { leads: false })).toBe('');
		expect(leadOnlyText('sent', { what: 'edit', shown: false }, { leads: false })).toBe('');
		expect(changesPlan('confirmed', rename)).toBe(false);
		expect(leadOnlyText('confirmed', rename, { leads: false })).toBe('');
	});
});
