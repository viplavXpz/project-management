import { describe, expect, it } from 'vitest';
import { inviteRequest, inviteRoles, roleOptions } from './invite-roles';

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

	it('moving from Freelancer to Lead Artist stops being a freelancer', () => {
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

describe('sales roles in the invite dialog', () => {
	const studio = [
		{ id: 'a', name: 'Admin' },
		{ id: 'r', name: 'Artist' }
	];
	const sales = [
		{ id: 's1', name: 'Sales rep' },
		{ id: 's2', name: 'Sales manager' }
	];

	it('come after the studio roles and are marked as sales only', () => {
		expect(roleOptions(studio, sales, false)).toEqual([
			{ value: 'a', label: 'Admin' },
			{ value: 'r', label: 'Artist' },
			{ value: 's1', label: 'Sales rep', hint: 'Sales only' },
			{ value: 's2', label: 'Sales manager', hint: 'Sales only' }
		]);
	});

	it('are not offered to someone who must be a freelancer (sales staff sign in with Google)', () => {
		expect(roleOptions(studio, sales, true).map((o) => o.value)).toEqual(['a', 'r']);
	});

	it('leave the list as it was when the inviter can give none', () => {
		expect(roleOptions(studio, [], false).map((o) => o.value)).toEqual(['a', 'r']);
	});

	it('a sales role is sent to the sales invitation, with the email only', () => {
		expect(
			inviteRequest({ name: 'Rhea', email: 'rhea@xperie.nz', phone: '+91 98765 43210', roleId: 's1', sales: true, freelancer: false, endsOn: '' })
		).toEqual({
			path: '/api/admin/invitations/sales',
			body: { display_name: 'Rhea', email: 'rhea@xperie.nz', role_id: 's1' }
		});
	});

	it('a studio role is sent to the studio invitation as before', () => {
		expect(
			inviteRequest({ name: 'Fay', email: 'fay@gmail.com', phone: ' ', roleId: 'f', sales: false, freelancer: true, endsOn: '2027-03-31' })
		).toEqual({
			path: '/api/admin/invitations/studio',
			body: { display_name: 'Fay', email: 'fay@gmail.com', role_id: 'f', is_freelancer: true, access_ends_on: '2027-03-31' }
		});
		expect(
			inviteRequest({ name: 'Ann', email: 'ann@gmail.com', phone: '+91 98765 43210', roleId: 'r', sales: false, freelancer: true, endsOn: '' }).body
		).toEqual({ display_name: 'Ann', email: 'ann@gmail.com', phone: '+91 98765 43210', role_id: 'r', is_freelancer: true });
	});
});
