import { describe, expect, it } from 'vitest';
import { raiseSentence, raisesAccess } from './roles';

const role = (name: string, key: string | null, caps: string[], scope = 'assigned') => ({
	name,
	builtin_key: key,
	caps,
	project_scope: scope
});
const artist = role('Artist', 'artist', ['project.view', 'work.status_own']);
const freelancer = role('Freelancer', 'freelancer', ['project.view']);
const lead = role('Lead', 'lead', ['project.view', 'work.status_own', 'project.create', 'schedule.view_all'], 'all');
const admin = role('Admin', 'admin', ['project.view', 'project.create', 'users.manage', 'settings.manage', 'audit.view'], 'all');

describe('role changes', () => {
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
