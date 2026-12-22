import { describe, expect, it } from 'vitest';
import { MESSAGES } from './errors';
import { personRoleChoices, studioAreaRoles, teamLinkFor } from './person-roles';

const role = (id: string, name: string, area: string, side = 'studio') => ({ id, name, area, side });
const admin = role('a', 'Admin', 'studio');
const lead = role('l', 'Lead Artist', 'studio');
const artist = role('r', 'Artist', 'studio');
const free = role('f', 'Freelancer', 'studio');
const rep = role('sr', 'Sales rep', 'sales');
const slead = role('sl', 'Sales manager', 'sales');
const client = role('c', 'Client viewer', 'studio', 'client');
const all = [admin, lead, artist, free, rep, slead, client];
const names = (xs: { label: string }[]) => xs.map((x) => x.label);

describe('personRoleChoices', () => {
	it('a studio person is offered studio and sales roles, in one list', () => {
		const out = personRoleChoices(all, { role_id: 'r', is_freelancer: false }, () => true);
		expect(names(out)).toEqual(['Admin', 'Lead Artist', 'Artist', 'Freelancer', 'Sales rep', 'Sales manager']);
		expect(out.find((o) => o.value === 'sr')).toMatchObject({ label: 'Sales rep' });
	});
	it('a sales person is offered the same list and their own role stays in it', () => {
		const out = personRoleChoices(all, { role_id: 'sl', is_freelancer: false }, () => true);
		expect(out.map((o) => o.value)).toContain('sl');
		expect(out.map((o) => o.value)).toContain('r');
	});
	it('a freelancer is never offered a sales role', () => {
		const out = personRoleChoices(all, { role_id: 'f', is_freelancer: true }, () => true);
		expect(names(out)).toEqual(['Admin', 'Lead Artist', 'Artist', 'Freelancer']);
	});
	it('roles beyond the viewer are left out, except the person\'s current one', () => {
		const out = personRoleChoices(all, { role_id: 'a', is_freelancer: false }, (id) => id !== 'a' && id !== 'l');
		expect(names(out)).toEqual(['Admin', 'Artist', 'Freelancer', 'Sales rep', 'Sales manager']);
	});
	it('client roles are never offered', () => {
		expect(names(personRoleChoices(all, { role_id: 'r', is_freelancer: false }, () => true))).not.toContain('Client viewer');
	});
});

describe('studioAreaRoles', () => {
	it('keeps studio roles only: the sales roles come from their own invitation list', () => {
		expect(studioAreaRoles(all).map((r) => r.id)).toEqual(['a', 'l', 'r', 'f']);
	});
});

describe('error words', () => {
	it('says what to do when leads must move first', () => {
		expect(MESSAGES.move_leads_first).toBe('Move their leads first, on the Team board (under Sales team in the menu).');
	});
	it('has plain words for the other role refusals', () => {
		for (const code of ['own_role_to_sales', 'sales_role_fixed', 'role_area_mismatch', 'role_not_allowed_for_freelancer']) {
			expect(MESSAGES[code], code).toBeTruthy();
			expect(MESSAGES[code]).not.toContain('!');
		}
	});
});

describe('teamLinkFor', () => {
	it('links to the Sales team page only for move_leads_first and only when it can be opened', () => {
		expect(teamLinkFor('move_leads_first', ['sales.settings'])).toBe('/sales/team');
		expect(teamLinkFor('move_leads_first', ['sales.use'])).toBeNull();
		expect(teamLinkFor('last_admin', ['sales.settings'])).toBeNull();
		expect(teamLinkFor(null, ['sales.settings'])).toBeNull();
	});
});
