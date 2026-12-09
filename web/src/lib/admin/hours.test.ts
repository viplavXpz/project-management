import { describe, expect, it } from 'vitest';
import { timeLabel, timeOptions } from './hours';

describe('timeLabel', () => {
	it('writes a time of day the way people say it', () => {
		expect(timeLabel('09:00')).toBe('9:00 am');
		expect(timeLabel('18:30')).toBe('6:30 pm');
		expect(timeLabel('00:00')).toBe('12:00 am');
		expect(timeLabel('12:00')).toBe('12:00 pm');
	});
});

describe('timeOptions', () => {
	it('offers every half hour of the day in order', () => {
		const o = timeOptions();
		expect(o).toHaveLength(48);
		expect(o[0]).toEqual({ value: '00:00', label: '12:00 am' });
		expect(o[19]).toEqual({ value: '09:30', label: '9:30 am' });
	});
	it('keeps a saved time that is not on a half hour, in its place', () => {
		const o = timeOptions(['09:15', '18:00']);
		expect(o).toHaveLength(49);
		expect(o.map((x) => x.value).indexOf('09:15')).toBe(19);
	});
});
