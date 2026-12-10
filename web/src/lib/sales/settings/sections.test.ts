import { describe, expect, it } from 'vitest';
import { defaultSection, findSection, settingsSections } from './sections';

const lead = { sales_caps: ['sales.use', 'sales.settings'], studio_caps: [] as string[] };
const admin = {
	sales_caps: ['sales.use', 'sales.settings', 'sales.calling_admin'],
	studio_caps: ['users.manage']
};

describe('settings sections', () => {
	it('lists_the_eight_sections_in_order_for_an_admin', () => {
		expect(settingsSections(admin).map((s) => s.label)).toEqual([
			'Statuses', 'The day', 'Team', 'Calling', 'WhatsApp', 'Email and meetings', 'Team board', 'Reasons'
		]);
	});

	it('hides_team_and_calling_from_the_sales_lead', () => {
		expect(settingsSections(lead).map((s) => s.slug)).toEqual(['statuses', 'day', 'whatsapp', 'email', 'board', 'reasons']);
	});

	it('shows_nothing_without_sales_settings', () => {
		expect(settingsSections({ sales_caps: ['sales.use'], studio_caps: ['users.manage'] })).toEqual([]);
		expect(defaultSection({ sales_caps: ['sales.use'] })).toBeNull();
	});

	it('hides_team_while_previewing_as_someone_else', () => {
		expect(settingsSections({ ...admin, preview_of: 'x' }).map((s) => s.slug)).not.toContain('team');
	});

	it('opens_the_first_section_the_person_may_see', () => {
		expect(defaultSection(lead)?.slug).toBe('statuses');
	});

	it('finds_a_section_only_when_it_may_be_seen', () => {
		expect(findSection(lead, 'team')).toBeNull();
		expect(findSection(admin, 'team')?.label).toBe('Team');
		expect(findSection(admin, 'nope')).toBeNull();
	});
});
