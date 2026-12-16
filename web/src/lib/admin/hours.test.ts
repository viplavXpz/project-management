import { describe, expect, it } from 'vitest';
import { timeLabel, timeOptions } from './hours';

describe('timeLabel', () => {
	// The app's one 24-hour clock (review 2.2, docs/glossary.md).
	it('writes a time of day on the 24-hour clock', () => {
		expect(timeLabel('09:00')).toBe('09:00');
		expect(timeLabel('18:30')).toBe('18:30');
		expect(timeLabel('00:00')).toBe('00:00');
		expect(timeLabel('12:00')).toBe('12:00');
	});
});

describe('timeOptions', () => {
	it('offers every half hour of the day in order', () => {
		const o = timeOptions();
		expect(o).toHaveLength(48);
		expect(o[0]).toEqual({ value: '00:00', label: '00:00' });
		expect(o[19]).toEqual({ value: '09:30', label: '09:30' });
	});
	it('keeps a saved time that is not on a half hour, in its place', () => {
		const o = timeOptions(['09:15', '18:00']);
		expect(o).toHaveLength(49);
		expect(o.map((x) => x.value).indexOf('09:15')).toBe(19);
	});
});
