import { describe, expect, it } from 'vitest';
import { insideHours, localTime, countryNameOf } from './local-time';

// 09:56 UTC is 15:26 in Kolkata, 04:56 in New York (winter), 09:56 in London.
const now = new Date('2026-12-01T09:56:00Z');

describe('localTime', () => {
	it('reads the time of day in the zone, in the portal wording', () => {
		expect(localTime('Asia/Kolkata', now)).toBe('3:26 pm');
		expect(localTime('Europe/London', now)).toBe('9:56 am');
		expect(localTime('America/New_York', now)).toBe('4:56 am');
	});
	it('handles midnight and noon', () => {
		expect(localTime('UTC', new Date('2026-12-01T00:05:00Z'))).toBe('12:05 am');
		expect(localTime('UTC', new Date('2026-12-01T12:00:00Z'))).toBe('12:00 pm');
	});
	it('is empty for an unknown zone', () => {
		expect(localTime('Mars/Base', now)).toBe('');
		expect(localTime(null, now)).toBe('');
	});
});

describe('insideHours', () => {
	it('is true between the hours in that zone', () => {
		expect(insideHours('Asia/Kolkata', now, '09:00', '18:00')).toBe(true);
		expect(insideHours('America/New_York', now, '09:00', '18:00')).toBe(false);
	});
	it('ends at the closing minute', () => {
		expect(insideHours('UTC', new Date('2026-12-01T18:00:00Z'), '09:00', '18:00')).toBe(false);
		expect(insideHours('UTC', new Date('2026-12-01T17:59:00Z'), '09:00', '18:00')).toBe(true);
	});
	it('is false for an unknown zone', () => {
		expect(insideHours('Mars/Base', now, '09:00', '18:00')).toBe(false);
	});
});

describe('a country code as a name', () => {
	it('writes the name', () => {
		expect(countryNameOf('IN')).toBe('India');
		expect(countryNameOf('gb')).toBe('United Kingdom');
	});
	it('says nothing for what is not a code', () => {
		expect(countryNameOf('')).toBe('');
		expect(countryNameOf(null)).toBe('');
		expect(countryNameOf('India')).toBe('');
	});
});
