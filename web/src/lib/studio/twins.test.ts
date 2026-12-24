import { describe, expect, it } from 'vitest';
import { twinName, twinStarts } from './twins';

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
});
