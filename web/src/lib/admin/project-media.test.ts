import { describe, expect, it } from 'vitest';
import { mediaDeletedLine, shortDay, sizeText } from './project-media';

describe('project media wording', () => {
	it('reads days in IST', () => {
		// 20:00 UTC on 1 Dec is 01:30 IST on 2 Dec.
		expect(shortDay('2026-12-01T20:00:00Z')).toBe('2 Dec');
	});

	it('says who deleted and until when it can be restored', () => {
		expect(
			mediaDeletedLine({
				deleted_at: '2026-12-02T06:00:00Z',
				deleted_by: 'Asha',
				files: 3,
				restore_until: '2027-01-01T06:00:00Z',
				restorable: true
			})
		).toBe('Media deleted on 2 Dec by Asha · Restore until 1 Jan');
		expect(
			mediaDeletedLine({
				deleted_at: '2026-12-02T06:00:00Z',
				deleted_by: 'Asha',
				files: 3,
				restore_until: '2027-01-01T06:00:00Z',
				restorable: false
			})
		).toBe('Media deleted on 2 Dec by Asha · Being removed from storage');
	});

	it('sizes bytes', () => {
		expect(sizeText(512)).toBe('512 bytes');
		expect(sizeText(3072)).toBe('3.0 KB');
		expect(sizeText(540 * 1024 * 1024)).toBe('540 MB');
		expect(sizeText(3.25 * 1024 ** 3)).toBe('3.3 GB');
	});
});
