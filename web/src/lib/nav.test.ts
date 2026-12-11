import { describe, expect, it } from 'vitest';
import { landing } from './nav';

const lead = { side: 'studio', studio_caps: ['project.create', 'schedule.view_all'] };
const admin = { side: 'studio', studio_caps: ['users.manage'] };
const artist = { side: 'studio', studio_caps: ['project.view', 'work.status_own'] };
const client = { side: 'client', studio_caps: [] };

describe('landing (redesign spec 4)', () => {
	it('each_role_lands_on_its_own_page', () => {
		expect([lead, admin, artist, client].map(landing)).toEqual(['home', 'home', 'work', 'client']);
	});
});
