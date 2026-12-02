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
		expect(names(mainLinks(lead, '/', false))).toEqual(['Home', 'Schedule']);
		expect(names(mainLinks(lead, '/', true))).toEqual(['Home', 'Schedule', 'My work']);
		expect(names(mainLinks(lead, '/my-work', false))).toEqual(['Home', 'Schedule', 'My work']);
		expect(names(mainLinks(artist, '/my-work', false))).toEqual(['My work', 'Projects']);
		expect(mainLinks(client, '/', true)).toEqual([]);
	});

	it('only_the_section_the_person_is_in_is_current_and_settings_is_none_of_them', () => {
		const current = (me: typeof lead, path: string) => names(mainLinks(me, path, true).filter((l) => l.current));
		expect(current(lead, '/projects/abc/versions')).toEqual(['Home']);
		expect(current(lead, '/schedule')).toEqual(['Schedule']);
		expect(current(lead, '/settings/notifications')).toEqual([]);
		expect(current(lead, '/admin/people')).toEqual([]);
		expect(current(artist, '/projects/abc')).toEqual(['Projects']);
	});
});
