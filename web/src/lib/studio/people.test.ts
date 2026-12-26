import { describe, expect, it } from 'vitest';
import { leadsProject, removable } from './people';

const row = { reaches_all: false, creator: false, contact: false };
const none = new Set<string>();

describe('leadsProject (round 5, B16: taking people off is the Lead\'s)', () => {
	it('is the creator, the contact, a role reaching every project, or whoever manages people', () => {
		expect(leadsProject({ ...row, creator: true }, none, none)).toBe(true);
		expect(leadsProject({ ...row, contact: true }, none, none)).toBe(true);
		expect(leadsProject({ ...row, reaches_all: true }, none, none)).toBe(true);
		expect(leadsProject(undefined, none, new Set(['users.manage']))).toBe(true);
		// The Lead's share right on this project (an Admin or a Lead Artist reading the page).
		expect(leadsProject(undefined, new Set(['version.share']), none)).toBe(true);
	});

	it('is not an artist assigned to a colleague\'s project, whatever their role holds elsewhere', () => {
		// Their role's own list holds version.share and task.assign; on this project they hold neither
		// the share right nor the people right.
		const studio = new Set(['version.share', 'task.assign', 'project.edit']);
		expect(leadsProject(row, new Set(['task.assign', 'version.upload']), studio)).toBe(false);
		expect(leadsProject(undefined, none, studio)).toBe(false);
	});
});

describe('removable', () => {
	it('offers "Remove from project" to the Lead only', () => {
		expect(removable(row, true)).toBe(true);
		expect(removable({ ...row, creator: true }, true)).toBe(true);
		expect(removable(row, false)).toBe(false);
		expect(removable({ ...row, contact: true }, false)).toBe(false);
	});

	it('never offers a role reaching every project', () => {
		for (const leads of [false, true]) {
			expect(removable({ ...row, reaches_all: true }, leads)).toBe(false);
			expect(removable({ reaches_all: true, creator: true, contact: true }, leads)).toBe(false);
		}
	});
});
