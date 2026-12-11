import { describe, expect, it } from 'vitest';
import { landing, mainLinks } from './nav';

const lead = { side: 'studio', studio_caps: ['project.create', 'schedule.view_all'] };
const admin = { side: 'studio', studio_caps: ['users.manage'] };
const artist = { side: 'studio', studio_caps: ['project.view', 'work.status_own'] };
const client = { side: 'client', studio_caps: [] };
const names = (l: { label: string }[]) => l.map((x) => x.label);

describe('landing and menu (redesign spec 4)', () => {
	it('each_role_lands_on_its_own_page', () => {
		expect([lead, admin, artist, client].map(landing)).toEqual(['home', 'home', 'work', 'client']);
	});

	it('the_menu_per_role', () => {
		// A Lead may create projects, so the client list (Admin) is theirs too.
		expect(names(mainLinks(lead, '/', false))).toEqual(['Home', 'Schedule', 'Admin']);
		expect(names(mainLinks(lead, '/', true))).toEqual(['Home', 'Schedule', 'My work', 'Admin']);
		expect(names(mainLinks(lead, '/my-work', false))).toEqual(['Home', 'Schedule', 'My work', 'Admin']);
		expect(names(mainLinks(admin, '/', false))).toEqual(['Home', 'Admin']);
		expect(names(mainLinks(artist, '/my-work', false))).toEqual(['My work', 'Projects']);
		expect(mainLinks(client, '/', true)).toEqual([]);
	});

	it('only_the_section_the_person_is_in_is_current_and_settings_is_none_of_them', () => {
		const current = (me: typeof lead, path: string) => names(mainLinks(me, path, true).filter((l) => l.current));
		expect(current(lead, '/projects/abc/versions')).toEqual(['Home']);
		expect(current(lead, '/schedule')).toEqual(['Schedule']);
		expect(current(lead, '/settings/notifications')).toEqual([]);
		expect(current(lead, '/settings/people')).toEqual(['Admin']);
		expect(current(admin, '/settings/people')).toEqual(['Admin']);
		expect(current(artist, '/projects/abc')).toEqual(['Projects']);
	});

	it('a_sales_only_user_lands_on_sales', () => {
		const rep = { side: 'studio', studio_caps: [], sales_caps: ['sales.use'] };
		expect(landing(rep)).toBe('sales');
		expect(names(mainLinks(rep, '/sales/today', false))).toEqual(['Sales']);
		expect(mainLinks(rep, '/sales/people', false)[0].current).toBe(true);
	});

	it('a_lead_with_sales_caps_sees_a_Sales_link_after_Schedule', () => {
		const both = { ...lead, sales_caps: ['sales.use', 'sales.see_all'] };
		expect(landing(both)).toBe('home');
		expect(names(mainLinks(both, '/', false))).toEqual(['Home', 'Schedule', 'Sales', 'Admin']);
		expect(names(mainLinks(both, '/', true))).toEqual(['Home', 'Schedule', 'Sales', 'My work', 'Admin']);
		const artistToo = { ...artist, sales_caps: ['sales.use'] };
		expect(names(mainLinks(artistToo, '/my-work', false))).toEqual(['My work', 'Projects', 'Sales']);
	});

	it('a_studio_user_without_sales_caps_sees_no_Sales_link', () => {
		for (const me of [lead, admin, artist, { ...lead, sales_caps: [] }]) {
			expect(names(mainLinks(me, '/', true))).not.toContain('Sales');
		}
		expect(mainLinks({ ...client, sales_caps: ['sales.use'] }, '/', true)).toEqual([]);
	});

	it('a_lead_who_does_work_always_sees_my_work_so_it_never_comes_and_goes', () => {
		const doer = { side: 'studio', studio_caps: ['project.create', 'schedule.view_all', 'work.status_own'] };
		expect(names(mainLinks(doer, '/', false))).toContain('My work');
	});

	it('admin_goes_to_the_first_admin_page_the_person_may_open', () => {
		expect(mainLinks(admin, '/', false).find((l) => l.label === 'Admin')?.href).toBe('/settings/people');
		expect(mainLinks(lead, '/', false).find((l) => l.label === 'Admin')?.href).toBe('/settings/clients');
		expect(mainLinks(artist, '/', false).find((l) => l.label === 'Admin')).toBeUndefined();
	});
});
