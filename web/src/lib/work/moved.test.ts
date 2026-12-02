import { describe, expect, it } from 'vitest';
import { movedLabel, reconcile } from './moved';

const DAY = 24 * 60 * 60 * 1000;
describe('moved dates', () => {
	it('remembers the first sight without saying anything', () => {
		const s = reconcile(undefined, { start: '2026-12-08', end: '2026-12-11' }, 0);
		expect(movedLabel(s, 0)).toBeNull();
	});
	it('says where the dates were for three days', () => {
		const first = reconcile(undefined, { start: '2026-12-08', end: '2026-12-11' }, 0);
		const moved = reconcile(first, { start: '2026-12-10', end: '2026-12-14' }, 1000);
		expect(movedLabel(moved, 2000)).toBe('Moved from 8–11 Dec');
		expect(movedLabel(moved, 1000 + 4 * DAY)).toBeNull();
	});
	it('unchanged dates keep what was there', () => {
		const first = reconcile(undefined, { start: '2026-12-08', end: '2026-12-11' }, 0);
		expect(reconcile(first, { start: '2026-12-08', end: '2026-12-11' }, 5)).toBe(first);
	});
});
