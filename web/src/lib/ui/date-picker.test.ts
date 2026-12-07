import { describe, expect, it } from 'vitest';
import { plusWeek } from './date-picker';

describe('plusWeek', () => {
	it('adds_seven_days', () => {
		expect(plusWeek('2026-12-07')).toBe('2026-12-14');
	});
	it('crosses_the_year', () => {
		expect(plusWeek('2026-12-28')).toBe('2027-01-04');
	});
	it('is_null_after_max', () => {
		expect(plusWeek('2026-12-07', undefined, '2026-12-10')).toBeNull();
	});
	it('is_null_before_min', () => {
		expect(plusWeek('2026-12-07', '2026-12-20')).toBeNull();
	});
	it('allows_the_limits_themselves', () => {
		expect(plusWeek('2026-12-07', '2026-12-14', '2026-12-14')).toBe('2026-12-14');
	});
});
