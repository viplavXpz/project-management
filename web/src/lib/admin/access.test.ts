import { describe, expect, it } from 'vitest';
import { adminAccess, firstAdminPage } from './access';

/** The pages (by name) the person's rights open, in Settings' order. */
const pages = (caps: string[]) => {
	const a = adminAccess(caps);
	return (['people', 'roles', 'clients', 'calendar', 'health', 'audit'] as const).filter((k) => a[k]);
};

describe('who may open which of Settings\' Studio and System pages', () => {
	it('an_admin_opens_six_pages_and_health_is_one_page', () => {
		const caps = ['users.manage', 'roles.manage', 'project.create', 'settings.manage', 'audit.view'];
		expect(pages(caps)).toEqual(['people', 'roles', 'clients', 'calendar', 'health', 'audit']);
		expect(firstAdminPage(adminAccess(caps))).toBe('/settings/people');
	});

	it('a_lead_without_settings_or_users_has_no_health', () => {
		expect(pages(['project.create', 'schedule.view_all'])).toEqual(['clients']);
		expect(adminAccess(['audit.view']).health).toBe(false);
	});

	it('people_with_only_users_manage_see_the_messages_part_of_health', () => {
		const a = adminAccess(['users.manage']);
		expect(a.health).toBe(true);
		expect(a.messages).toBe(true);
		expect(a.system).toBe(false);
	});

	it('roles_is_its_own_page_and_needs_the_roles_capability', () => {
		expect(pages(['roles.manage'])).toEqual(['roles']);
		expect(firstAdminPage(adminAccess(['roles.manage']))).toBe('/settings/roles');
		expect(pages(['users.manage'])).toEqual(['people', 'health']);
	});

	it('no_admin_screen_means_no_first_page', () => {
		expect(firstAdminPage(adminAccess(['project.view']))).toBeNull();
	});
});
