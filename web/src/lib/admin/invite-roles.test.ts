import { describe, expect, it } from 'vitest';
import { inviteRoles } from './invite-roles';

type R = {
	id: string;
	builtin_key?: string | null;
	project_scope: string;
	caps_fixed: boolean;
};
const admin: R = {
	id: 'a',
	builtin_key: 'admin',
	project_scope: 'all',
	caps_fixed: true
};
const lead: R = {
	id: 'l',
	builtin_key: 'lead',
	project_scope: 'all',
	caps_fixed: true
};
const artist: R = {
	id: 'r',
	builtin_key: 'artist',
	project_scope: 'assigned',
	caps_fixed: false
};
const free: R = {
	id: 'f',
	builtin_key: 'freelancer',
	project_scope: 'assigned',
	caps_fixed: false
};
const all = [admin, lead, artist, free];

describe('inviteRoles', () => {
	it('choosing the Freelancer role keeps every role in the list', () => {
		const r = inviteRoles(all, free, false);
		expect(r.offered.map((x) => x.id)).toEqual(['a', 'l', 'r', 'f']);
		expect(r.freelancer).toBe(true);
	});

	it('moving from Freelancer to Lead stops being a freelancer', () => {
		expect(inviteRoles(all, lead, false).freelancer).toBe(false);
	});

	it('a person who must be a freelancer only gets roles limited to their projects', () => {
		const r = inviteRoles(all, free, true);
		expect(r.offered.map((x) => x.id)).toEqual(['r', 'f']);
		expect(r.freelancer).toBe(true);
	});

	it('an artist picked for someone who must freelance still counts as a freelancer', () => {
		expect(inviteRoles(all, artist, true).freelancer).toBe(true);
	});
});
