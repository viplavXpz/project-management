import { describe, expect, it } from 'vitest';
import { removable } from './people';

const row = { reaches_all: false, creator: false, contact: false };

describe('removable (round 4, 7.6)', () => {
	it('keeps the creator from a reader who neither leads the project nor manages people', () => {
		expect(removable({ ...row, creator: true }, new Set(['project.view']))).toBe(false);
		expect(removable({ ...row, contact: true }, new Set())).toBe(false);
	});

	it('lets whoever manages people or leads the project take the creator off', () => {
		expect(removable({ ...row, creator: true }, new Set(['users.manage']))).toBe(true);
		expect(removable({ ...row, contact: true }, new Set(['version.share']))).toBe(true);
	});

	it('never offers a role reaching every project', () => {
		for (const caps of [new Set<string>(), new Set(['users.manage', 'version.share'])]) {
			expect(removable({ ...row, reaches_all: true }, caps)).toBe(false);
			expect(removable({ reaches_all: true, creator: true, contact: true }, caps)).toBe(false);
		}
	});

	it('lets anyone who sees the list take an assigned colleague off', () => {
		expect(removable(row, new Set())).toBe(true);
	});
});
