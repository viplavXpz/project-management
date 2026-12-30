import { describe, expect, it } from 'vitest';
import { meetingTimeLabel, meetingTimeOptions, timeLabel, timeOptions, typedMeetingTime } from './hours';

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

describe('meeting time pickers', () => {
	it('writes the twelve-hour reading beside the time', () => {
		expect(meetingTimeLabel('14:00')).toBe('14:00 (2 PM)');
		expect(meetingTimeLabel('02:00')).toBe('02:00 (2 AM)');
		expect(meetingTimeLabel('09:30')).toBe('09:30 (9:30 AM)');
		expect(meetingTimeLabel('12:00')).toBe('12:00 (12 PM)');
		expect(meetingTimeLabel('00:00')).toBe('00:00 (12 AM)');
		expect(meetingTimeOptions()[28]).toEqual({ value: '14:00', label: '14:00 (2 PM)' });
	});
	it('reads an hour of 1 to 7 typed alone as the afternoon', () => {
		expect(typedMeetingTime('2')).toBe('14:00');
		expect(typedMeetingTime('7')).toBe('19:00');
		expect(typedMeetingTime('9')).toBe('09:00');
		expect(typedMeetingTime('02')).toBe('02:00');
		expect(typedMeetingTime('12')).toBe('12:00');
		expect(typedMeetingTime('23')).toBe('23:00');
		expect(typedMeetingTime('0')).toBeNull();
		expect(typedMeetingTime('24')).toBeNull();
	});
});
