import { describe, expect, it } from 'vitest';
import { scheduleTwinNames, twinName, twinStarts } from './twins';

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
	it('works out the Schedule\'s twins from the projects on it, by their earliest bar', () => {
		// A viewer on one "Alpha" only still sees both told apart (round 4, stu 5).
		const projects = [
			{ id: 'a1', name: 'Alpha', code: 'P-001' },
			{ id: 'a2', name: 'alpha ', code: 'P-007' },
			{ id: 'b', name: 'Beta', code: 'P-002' }
		];
		const bars = [
			{ project_id: 'a1', start: '2026-12-02' },
			{ project_id: 'a1', start: '2026-11-25' },
			{ project_id: 'a2', start: '2026-12-15' },
			{ project_id: 'b', start: '2026-11-01' }
		];
		expect(scheduleTwinNames(projects, bars, '2026-12-24')).toEqual({ a1: 'Alpha (from Wed 25 Nov)', a2: 'alpha (from Tue 15 Dec)' });
		// Twins whose first bars fall on one day, or with no bar in the window, show their codes.
		expect(scheduleTwinNames(projects, [{ project_id: 'a1', start: '2026-12-15' }, ...bars.slice(2)], '2026-12-24')).toEqual({
			a1: 'Alpha (P-001)',
			a2: 'alpha (P-007)'
		});
		expect(scheduleTwinNames(projects.slice(1), bars, '2026-12-24')).toEqual({});
	});
});
