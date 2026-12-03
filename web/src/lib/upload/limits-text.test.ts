import { describe, expect, it } from 'vitest';
import { codeText, FILE_FAILURE_TEXT, FINAL_TOO_LARGE_TEXT } from '$lib/admin/errors';

describe('small-server upload words', () => {
	it('says what to do with a review file over 2 GB', () => {
		expect(codeText('file_too_large')).toBe('This file is over 2 GB. Upload a 1080p preview, or add it as a final file.');
	});

	it('has its own words for a final over 10 GB', () => {
		expect(FINAL_TOO_LARGE_TEXT).toContain('10 GB');
		expect(FINAL_TOO_LARGE_TEXT).not.toContain('1080p');
	});

	it('names a way out of an image with too many pixels', () => {
		const text = FILE_FAILURE_TEXT.image_too_large;
		expect(text).toContain('Save a smaller copy');
		expect(text).toContain('upload it again');
		expect(text).not.toContain('250 megapixels');
	});
});
