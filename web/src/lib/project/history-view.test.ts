import { describe, expect, it } from 'vitest';
import { inFilter, monthHeading } from './history-view';

describe('history-view', () => {
	it('narrows by kind', () => {
		expect(inFilter('date_change_approved', 'dates')).toBe(true);
		expect(inFilter('version_approved', 'dates')).toBe(false);
		expect(inFilter('finals_released', 'delivery')).toBe(true);
		expect(inFilter(undefined, 'all')).toBe(true);
		expect(inFilter(undefined, 'dates')).toBe(false);
	});
	it('names the month', () => {
		expect(monthHeading('2026-12-12')).toBe('December 2026');
	});
});
