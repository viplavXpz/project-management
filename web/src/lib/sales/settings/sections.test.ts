import { describe, expect, it } from 'vitest';
import { defaultSection, findSection, settingsSections } from './sections';

const lead = { sales_caps: ['sales.use', 'sales.settings'], studio_caps: [] as string[] };
const admin = {
	sales_caps: ['sales.use', 'sales.settings', 'sales.calling_admin'],
	studio_caps: ['users.manage']
};

describe('settings sections', () => {
	it('lists_the_nine_sections_in_order_for_an_admin', () => {
		expect(settingsSections(admin).map((s) => s.label)).toEqual([
			// The glossary's names (review 2.1): Sales team, Flags and warnings; D3: Waiting for alone.
			'Statuses', 'The day', 'Sales team', 'Calling', 'WhatsApp', 'Email templates', 'Meeting reminders', 'Flags and warnings', 'Waiting for'
		]);
	});

	it('hides_calling_from_the_sales_lead', () => {
		expect(settingsSections(lead).map((s) => s.slug)).toEqual(['statuses', 'day', 'team', 'whatsapp', 'email', 'reminders', 'board', 'reasons']);
	});

	it('shows_nothing_without_sales_settings', () => {
		expect(settingsSections({ sales_caps: ['sales.use'], studio_caps: ['users.manage'] })).toEqual([]);
		expect(defaultSection({ sales_caps: ['sales.use'] })).toBeNull();
	});

	it('opens_the_first_section_the_person_may_see', () => {
		expect(defaultSection(lead)?.slug).toBe('statuses');
	});

	it('finds_a_section_only_when_it_may_be_seen', () => {
		expect(findSection(lead, 'calling')).toBeNull();
		expect(findSection(admin, 'team')?.label).toBe('Sales team');
		expect(findSection(admin, 'nope')).toBeNull();
	});
});
