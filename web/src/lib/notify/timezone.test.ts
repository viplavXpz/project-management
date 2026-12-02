import { describe, expect, it } from 'vitest';
import { shouldSendTimeZone, zoneLabel, zoneNames, zoneOptions } from './timezone';

describe('shouldSendTimeZone', () => {
	it('sends a detected zone that differs from the stored one', () => {
		expect(shouldSendTimeZone('Europe/London', { tz: 'Asia/Kolkata', source: 'default' })).toBe(true);
		expect(shouldSendTimeZone('Europe/London', { tz: 'Asia/Dubai', source: 'browser' })).toBe(true);
	});
	it('does not send the same zone again', () => {
		expect(shouldSendTimeZone('Asia/Kolkata', { tz: 'Asia/Kolkata', source: 'default' })).toBe(false);
		expect(shouldSendTimeZone('Europe/London', { tz: 'Europe/London', source: 'browser' })).toBe(false);
	});
	it('never overrides a zone the person chose', () => {
		expect(shouldSendTimeZone('Europe/London', { tz: 'Asia/Dubai', source: 'manual' })).toBe(false);
	});
	it('sends nothing when the browser cannot say', () => {
		expect(shouldSendTimeZone(null, { tz: 'Asia/Kolkata', source: 'default' })).toBe(false);
	});
});

describe('zoneNames', () => {
	it('always includes the current and detected zones, sorted and without repeats', () => {
		const names = zoneNames('Pacific/Kiritimati', 'Europe/London');
		expect(names).toContain('Pacific/Kiritimati');
		expect(names).toContain('Europe/London');
		expect(names).toContain('Asia/Kolkata');
		expect(new Set(names).size).toBe(names.length);
		expect(names).toEqual([...names].sort());
	});
});

describe('zone labels', () => {
	const winter = new Date('2026-12-02T06:00:00Z');
	it('names the place and the short zone, India as India', () => {
		expect(zoneLabel('Asia/Calcutta')).toBe('India, IST');
		expect(zoneLabel('Asia/Kolkata')).toBe('India, IST');
		expect(zoneLabel('Europe/London', winter)).toBe('London, GMT');
		expect(zoneLabel('America/New_York', winter)).toBe('New York, GMT-5');
		expect(zoneLabel('UTC')).toBe('UTC');
	});
	it('lists India once, marked as detected', () => {
		const india = zoneOptions('Asia/Calcutta', 'Asia/Kolkata').filter((o) => o.label.startsWith('India,'));
		expect(india).toEqual([{ value: 'Asia/Kolkata', label: 'India, IST (detected)' }]);
	});
});
