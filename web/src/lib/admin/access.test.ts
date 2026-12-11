import { describe, expect, it } from 'vitest';
import { adminAccess, adminTabs, firstAdminPage, tabIsCurrent } from './access';

const names = (caps: string[]) => adminTabs(adminAccess(caps)).map((t) => t.label);

describe('the admin strip', () => {
	it('an_admin_has_six_tabs_and_health_is_one_page', () => {
		const caps = ['users.manage', 'roles.manage', 'project.create', 'settings.manage', 'audit.view'];
		expect(names(caps)).toEqual(['People', 'Roles', 'Clients', 'Calendar', 'Health', 'Audit']);
		expect(firstAdminPage(adminAccess(caps))).toBe('/settings/people');
	});

	it('a_lead_without_settings_or_users_has_no_health', () => {
		expect(names(['project.create', 'schedule.view_all'])).toEqual(['Clients']);
		expect(adminAccess(['audit.view']).health).toBe(false);
	});

	it('people_with_only_users_manage_see_the_messages_part_of_health', () => {
		const a = adminAccess(['users.manage']);
		expect(a.health).toBe(true);
		expect(a.messages).toBe(true);
		expect(a.system).toBe(false);
	});

	it('roles_is_its_own_tab_and_needs_the_roles_capability', () => {
		const tabs = adminTabs(adminAccess(['roles.manage']));
		expect(tabs.map((t) => t.label)).toEqual(['Roles']);
		expect(tabs[0].href).toBe('/settings/roles');
		expect(tabIsCurrent(tabs[0], '/settings/roles/abc')).toBe(true);
		expect(names(['users.manage'])).toEqual(['People', 'Health']);
	});

	it('the_current_tab_follows_the_path', () => {
		const [people, roles, , , health] = adminTabs(adminAccess(['users.manage', 'roles.manage', 'project.create', 'settings.manage', 'audit.view']));
		expect(tabIsCurrent(people, '/settings/people/abc/data')).toBe(true);
		expect(tabIsCurrent(people, '/settings/roles/new')).toBe(false);
		expect(tabIsCurrent(roles, '/settings/roles/new')).toBe(true);
		expect(tabIsCurrent(health, '/settings/health')).toBe(true);
		expect(tabIsCurrent(health, '/settings/healthy')).toBe(false);
	});

	it('no_admin_screen_means_no_first_page', () => {
		expect(firstAdminPage(adminAccess(['project.view']))).toBeNull();
	});
});
