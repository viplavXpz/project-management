import { describe, expect, it } from 'vitest';
import { clientHead, studioHead } from './head';

const overview = (over: object = {}) =>
	({
		project: { name: 'Alpha' },
		today: '2026-12-09',
		milestones: [{ people: [{ name: 'Asha' }] }, { people: [{ name: 'Asha' }, { name: 'Bela' }] }, {}],
		...over
	}) as never;
const parts = (over: object = {}) => ({
	overview: overview(),
	plan: { plan_status: 'confirmed' } as never,
	dateChanges: [],
	projectPeople: { people: [{ name: 'Chitra', status: 'active' }, { name: 'Gone', status: 'withdrawn' }] } as never,
	studioPeople: null,
	contact: null,
	...over
});

describe('studioHead', () => {
	it('names everyone once: the client people who are still there, then who works on it', () => {
		expect(studioHead(parts()).everyone).toEqual(['Chitra', 'Asha', 'Bela']);
	});
	it('a sent plan or a pending date change waits for the client', () => {
		expect(studioHead(parts()).decisionWaits).toBe(false);
		expect(studioHead(parts({ plan: { plan_status: 'sent' } })).decisionWaits).toBe(true);
		expect(studioHead(parts({ dateChanges: [{ status: 'pending' }] })).decisionWaits).toBe(true);
		expect(studioHead(parts({ dateChanges: [{ status: 'accepted' }] })).decisionWaits).toBe(false);
	});
});

describe('clientHead', () => {
	const project = { name: 'Alpha', archived: false, delivery_date: '2026-12-22' } as never;
	const progress = { today: '2026-12-09', files_ready: null } as never;
	it('is the same title and line on every page of the project', () => {
		const head = clientHead(project, progress, []);
		expect(head.title).toBe('Alpha');
		expect(head.meta).toBe('We deliver Tue 22 Dec');
		expect(head.parent).toBeUndefined();
	});
	it('goes back to the list with two running projects, to the other one when archived', () => {
		expect(clientHead(project, progress, [{ id: 'b', name: 'Beta' }]).parent).toEqual({ label: 'Your projects', href: '/' });
		expect(clientHead({ name: 'Alpha', archived: true } as never, progress, [{ id: 'b', name: 'Beta' }]).parent).toEqual({ label: 'Beta', href: '/projects/b' });
	});
});
