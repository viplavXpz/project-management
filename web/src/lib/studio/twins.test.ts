import { describe, expect, it } from 'vitest';
import { projectStarts, scheduleTwinNames, twinName, twinStarts } from './twins';

describe('twin project names', () => {
	it('dates only the projects whose name another one shares', () => {
		const started = twinStarts([
			{ id: 'a1', name: 'Alpha', created_on: '2026-11-24' },
			{ id: 'a2', name: ' alpha ', created_on: '2026-12-01' },
			{ id: 'b', name: 'Beta', created_on: '2026-11-20' }
		]);
		expect(started).toEqual({ a1: '2026-11-24', a2: '2026-12-01' });
	});
	it('names a twin as the Projects list does', () => {
		expect(twinName('Alpha', '2026-11-24', '2026-12-24')).toBe('Alpha (started Tue 24 Nov)');
		expect(twinName('Beta', undefined)).toBe('Beta');
	});
	it("names the Schedule's twins from a fact that does not move with the window", () => {
		// A viewer on one "Alpha" only still sees both told apart (round 4, stu 5); the names come from
		// the start day or the code, never from the bars in view (round 5, stu 3).
		const projects = [
			{ id: 'a1', name: 'Alpha', code: 'P-001' },
			{ id: 'a2', name: 'alpha ', code: 'P-007' },
			{ id: 'b', name: 'Beta', code: 'P-002' }
		];
		const starts = projectStarts([
			{ id: 'a1', name: 'Alpha', created_on: '2026-11-24' },
			{ id: 'a2', name: 'alpha', created_on: '2026-12-01' },
			{ id: 'b', name: 'Beta', created_on: '2026-11-20' },
			{ id: 'c', name: 'Gamma', created_on: null }
		]);
		expect(starts).toEqual({ a1: '2026-11-24', a2: '2026-12-01', b: '2026-11-20' });
		// Worded as the Projects list words it (`twinName`).
		expect(scheduleTwinNames(projects, starts, '2026-12-24')).toEqual({ a1: 'Alpha (started Tue 24 Nov)', a2: 'alpha (started Tue 1 Dec)' });
		// A twin the viewer's list does not give a day for, or two started on one day: their codes.
		expect(scheduleTwinNames(projects, { a1: '2026-11-24' }, '2026-12-24')).toEqual({ a1: 'Alpha (started Tue 24 Nov)', a2: 'alpha (P-007)' });
		expect(scheduleTwinNames(projects, { a1: '2026-12-01', a2: '2026-12-01' }, '2026-12-24')).toEqual({ a1: 'Alpha (P-001)', a2: 'alpha (P-007)' });
		expect(scheduleTwinNames(projects, {}, '2026-12-24')).toEqual({ a1: 'Alpha (P-001)', a2: 'alpha (P-007)' });
		expect(scheduleTwinNames(projects.slice(1), starts, '2026-12-24')).toEqual({});
	});
});
