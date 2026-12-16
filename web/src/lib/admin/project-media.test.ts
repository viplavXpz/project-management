import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';
import { filesText, keptLine, mediaDeletedLine, shortDay, sizeText } from './project-media';

const base = {
	deleted_at: '2026-12-02T06:00:00Z',
	deleted_by: 'Asha',
	files: 3,
	restore_until: '2027-01-01T06:00:00Z',
	restorable: true,
	purged: false
};

describe('project media wording', () => {
	// The one short day form (review 2.2) names the year only for another year than today's.
	beforeAll(() => {
		vi.useFakeTimers();
		vi.setSystemTime(new Date('2026-12-10T06:00:00Z'));
	});
	afterAll(() => vi.useRealTimers());

	it('reads days in IST, with the year when it is another year', () => {
		// 20:00 UTC on 1 Dec is 01:30 IST on 2 Dec.
		expect(shortDay('2026-12-01T20:00:00Z')).toBe('Wed 2 Dec');
		expect(shortDay('2027-01-01T06:00:00Z')).toBe('Fri 1 Jan 2027');
	});

	it('says who deleted and until when it can be restored (gate P-11: the year)', () => {
		// The restore date falls in the next year, so it carries the year.
		expect(mediaDeletedLine(base)).toBe('Media deleted on Wed 2 Dec by Asha · Restore until Fri 1 Jan 2027');
	});

	it('tells "being removed" from "removed" (gate P-11: the purged state)', () => {
		expect(mediaDeletedLine({ ...base, restorable: false })).toBe(
			'Media deleted on Wed 2 Dec by Asha · Being removed from storage'
		);
		expect(mediaDeletedLine({ ...base, restorable: false, purged: true })).toBe(
			'Media deleted on Wed 2 Dec by Asha · Removed from storage'
		);
	});

	it('counts files in the singular and the plural (gate P-11)', () => {
		expect(filesText(1)).toBe('1 file');
		expect(filesText(0)).toBe('0 files');
		expect(filesText(3)).toBe('3 files');
		expect(keptLine(0, 0)).toBe('No media is stored for this project.');
		expect(keptLine(1, 2048)).toBe('1 file (2.0 KB) is kept for this archived project.');
		expect(keptLine(4, 2048)).toBe('4 files (2.0 KB) are kept for this archived project.');
	});

	it('sizes bytes', () => {
		expect(sizeText(512)).toBe('512 bytes');
		expect(sizeText(3072)).toBe('3.0 KB');
		expect(sizeText(540 * 1024 * 1024)).toBe('540 MB');
		expect(sizeText(3.25 * 1024 ** 3)).toBe('3.3 GB');
	});
});
