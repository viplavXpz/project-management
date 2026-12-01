import { describe, expect, it } from 'vitest';
import { shouldSendTimeZone, zoneNames } from './timezone';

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
