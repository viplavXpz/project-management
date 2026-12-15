import { describe, expect, it } from 'vitest';
import { freelancerBody, freelancerRoles, noEmailText, staffBody, staffChangeItems, staffChangeReady, staffChangeRequest, staffNotice, staffRoles, staffTitle } from './staff-change';

const me = { user_id: 'admin' };
const freelancer = { id: 'f1', side: 'studio', is_freelancer: true, status: 'active' };
const staff = { id: 's1', side: 'studio', is_freelancer: false, status: 'active' };
const labels = (p: Parameters<typeof staffChangeItems>[0]) => staffChangeItems(p, me).map((e) => ('label' in e ? e.label : ''));

describe('the row menu', () => {
	it('a freelancer row offers only "Make a staff member…"', () => {
		expect(labels(freelancer)).toEqual(['Make a staff member…']);
	});
	it('a staff row offers only "Make a freelancer…"', () => {
		expect(labels(staff)).toEqual(['Make a freelancer…']);
	});
	it("the Admin's own row offers neither", () => {
		expect(labels({ ...staff, id: 'admin' })).toEqual([]);
	});
	it('a client person offers neither', () => {
		expect(labels({ id: 'c1', side: 'client', is_freelancer: false, status: 'active' })).toEqual([]);
	});
	it('chooses the right change', () => {
		const seen: string[] = [];
		for (const p of [freelancer, staff]) {
			const [item] = staffChangeItems(p, me, (k) => seen.push(k));
			if (item && 'onselect' in item) item.onselect?.();
		}
		expect(seen).toEqual(['staff', 'freelancer']);
	});
});

const role = (id: string, over: Record<string, unknown> = {}) => ({ id, name: id, side: 'studio', area: 'studio', project_scope: 'all', builtin_key: null, ...over });

describe('the role lists', () => {
	const roles = [
		role('admin'),
		role('lead'),
		role('artist', { project_scope: 'assigned' }),
		role('freelancer', { project_scope: 'assigned', builtin_key: 'freelancer' }),
		role('sales_rep', { area: 'sales', project_scope: 'assigned' }),
		role('client', { side: 'client', project_scope: null })
	];
	it('freelancerRoles keeps only studio roles with Assigned scope', () => {
		expect(freelancerRoles(roles).map((r) => r.id)).toEqual(['artist', 'freelancer']);
	});
	it('staffRoles keeps studio-area roles, not Freelancer or a sales role', () => {
		expect(staffRoles(roles).map((r) => r.id)).toEqual(['admin', 'lead', 'artist']);
	});
	it("neither offers a role beyond the viewer's own", () => {
		expect(staffRoles(roles, (id) => id !== 'admin').map((r) => r.id)).toEqual(['lead', 'artist']);
	});
});

describe('the words and the call', () => {
	it('say it plainly', () => {
		expect(staffTitle('Meera')).toBe('Make Meera a staff member');
		expect(staffBody('meera@xperienz.test')).toBe('They will sign in with Google on the Xperienz team tab, using meera@xperienz.test. Their sign-in by code stops, and they are signed out now.');
		expect(freelancerBody).toBe('They will sign in with a code sent to their email or WhatsApp. Their Google sign-in stops, and they are signed out now.');
		expect(noEmailText('Meera')).toBe('Add an email for Meera first. Staff sign in with Google.');
		expect(staffNotice('Meera', 'meera@xperienz.test')).toBe('Tell Meera to sign in on the Xperienz team tab with meera@xperienz.test.');
	});
	it('sends the role, and the end date only for a freelancer', () => {
		expect(staffChangeRequest('staff', 'u1', 'r1', '2026-12-31')).toEqual({ path: '/api/admin/users/u1/make-staff', body: { role_id: 'r1' } });
		expect(staffChangeRequest('freelancer', 'u1', 'r1', '2026-12-31')).toEqual({
			path: '/api/admin/users/u1/make-freelancer',
			body: { role_id: 'r1', access_ends_on: '2026-12-31' }
		});
	});
	it('a freelancer needs a date before the button is ready', () => {
		expect(staffChangeReady('staff', 'r1', '')).toBe(true);
		expect(staffChangeReady('staff', '', '')).toBe(false);
		expect(staffChangeReady('freelancer', 'r1', '')).toBe(false);
		expect(staffChangeReady('freelancer', 'r1', '2026-12-31')).toBe(true);
	});
});
