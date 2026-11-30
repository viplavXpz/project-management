import { describe, expect, it } from 'vitest';
import { formatBytes, formatDuration, formatEta } from './format';

describe('formatBytes', () => {
	it('uses binary units, so the 10 GiB limit reads as 10 GB', () => {
		expect(formatBytes(0)).toBe('0 bytes');
		expect(formatBytes(1)).toBe('1 byte');
		expect(formatBytes(1023)).toBe('1023 bytes');
		expect(formatBytes(1024)).toBe('1 KB');
		expect(formatBytes(1536)).toBe('1.5 KB');
		expect(formatBytes(16 * 1024 * 1024)).toBe('16 MB');
		expect(formatBytes(1.2 * 1024 ** 3)).toBe('1.2 GB');
		expect(formatBytes(10 * 1024 ** 3)).toBe('10 GB');
		expect(formatBytes(123.456 * 1024 ** 2)).toBe('123 MB');
	});
	it('is empty for unusable input', () => {
		expect(formatBytes(Number.NaN)).toBe('');
		expect(formatBytes(-5)).toBe('');
	});
});

describe('formatDuration', () => {
	it('is m:ss, or h:mm:ss from an hour', () => {
		expect(formatDuration(0)).toBe('0:00');
		expect(formatDuration(5_400)).toBe('0:05');
		expect(formatDuration(62_000)).toBe('1:02');
		expect(formatDuration(3_723_000)).toBe('1:02:03');
		expect(formatDuration(null)).toBe('');
	});
});

describe('formatEta', () => {
	it('rounds to friendly words', () => {
		expect(formatEta(20)).toBe('less than a minute left');
		expect(formatEta(61)).toBe('about 1 min left');
		expect(formatEta(6 * 60 + 10)).toBe('about 6 min left');
		expect(formatEta(2 * 3600 + 15 * 60)).toBe('about 2 h 15 min left');
		expect(formatEta(3 * 3600)).toBe('about 3 h left');
		expect(formatEta(undefined)).toBe('');
		expect(formatEta(Number.POSITIVE_INFINITY)).toBe('');
	});
});
