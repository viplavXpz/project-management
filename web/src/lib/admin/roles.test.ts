import { describe, expect, it } from 'vitest';
import { adminCapsGained, changedCaps, raiseSentence, raisesAccess } from './roles';

const role = (name: string, key: string | null, caps: string[], scope = 'assigned', area = 'studio') => ({
	name,
	builtin_key: key,
	caps,
	project_scope: scope,
	area
});
const artist = role('Artist', 'artist', ['project.view', 'work.status_own']);
const freelancer = role('Freelancer', 'freelancer', ['project.view']);
const lead = role('Lead Artist', 'lead', ['project.view', 'work.status_own', 'project.create', 'schedule.view_all'], 'all');
const admin = role('Admin', 'admin', ['project.view', 'project.create', 'users.manage', 'settings.manage', 'audit.view'], 'all');

describe('role changes', () => {
	it('a_sales_role_is_not_a_raise_into_the_studio_but_leaving_one_for_the_studio_is_judged_as_before', () => {
		const rep = role('Sales rep', 'sales_rep', ['sales.use'], 'all', 'sales');
		const salesLead = role('Sales manager', 'sales_lead', ['sales.use', 'sales.see_all'], 'all', 'sales');
		expect(raisesAccess(artist, rep)).toBe(false);
		expect(raisesAccess(lead, salesLead)).toBe(false);
		expect(raisesAccess(rep, salesLead)).toBe(false);
		expect(raisesAccess(rep, lead)).toBe(true);
		expect(raisesAccess(rep, artist)).toBe(false);
	});

	it('raising_to_lead_or_admin_asks', () => {
		expect(raisesAccess(artist, lead)).toBe(true);
		expect(raisesAccess(artist, admin)).toBe(true);
		expect(raisesAccess(lead, admin)).toBe(true);
		expect(raisesAccess(null, lead)).toBe(true);
	});

	it('lowering_or_keeping_acts_at_once', () => {
		expect(raisesAccess(admin, lead)).toBe(false);
		expect(raisesAccess(lead, artist)).toBe(false);
		expect(raisesAccess(artist, freelancer)).toBe(false);
		expect(raisesAccess(lead, lead)).toBe(false);
	});

	it('a_custom_role_that_gains_an_admin_permission_asks', () => {
		const custom = role('Billing', null, ['project.view', 'audit.view']);
		expect(raisesAccess(artist, custom)).toBe(true);
		expect(raisesAccess(custom, artist)).toBe(false);
	});

	it('a_custom_role_that_reaches_all_projects_asks', () => {
		const wide = role('Producer', null, ['project.view'], 'all');
		expect(raisesAccess(artist, wide)).toBe(true);
		expect(raisesAccess(wide, wide)).toBe(false);
	});

	it('the_question_names_what_the_person_will_see', () => {
		expect(raiseSentence('Lena', admin)).toBe('Lena will see people, health and the audit log, and can erase personal data.');
		expect(raiseSentence('Lena', lead)).toContain('every project');
	});
});

describe('a role page: what was turned on, what changed', () => {
	it('only Admin-level rights newly ticked are gained', () => {
		expect(adminCapsGained(['project.view'], ['project.view', 'roles.manage', 'users.manage'])).toEqual(['roles.manage', 'users.manage']);
		expect(adminCapsGained(['roles.manage'], ['roles.manage', 'project.view'])).toEqual([]);
	});
	it('changed boxes are those on one side only', () => {
		expect(changedCaps(['a', 'b'], ['b', 'c']).sort()).toEqual(['a', 'c']);
		expect(changedCaps(['a'], ['a'])).toEqual([]);
	});
});
