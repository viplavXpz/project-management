import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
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

	it('offers a way out when a file needs too much working space', () => {
		const text = FILE_FAILURE_TEXT.too_large_for_scratch;
		expect(text).toContain('1080p preview');
		expect(text).toContain('final file');
	});

	it('names a way out of an image with too many pixels', () => {
		const text = FILE_FAILURE_TEXT.image_too_large;
		expect(text).toContain('Save a smaller copy');
		expect(text).toContain('upload it again');
		expect(text).toContain('under 45 megapixels, for example 7680 x 4320');
		expect(text).not.toContain('250 megapixels');
	});

	it('keeps the 45 megapixels true: they follow the general worker memory in the compose file', () => {
		// crates/worker/src/pipelines/image.rs: cap = (memory - 512 MiB) / 24 bytes per pixel.
		const compose = readFileSync(fileURLToPath(new URL('../../../../deploy/docker-compose.yml', import.meta.url)), 'utf8');
		const m = /WORKER_GENERAL_MEM:-(\d+)m\}/.exec(compose);
		expect(m, 'WORKER_GENERAL_MEM default').not.toBeNull();
		const memory = Number(m![1]) * 1024 * 1024;
		const megapixels = (memory - 512 * 1024 * 1024) / 24 / 1e6;
		// The sentence says "under 45": the real limit must not be below 44 or above 45, and the
		// example (8K, 33.2 MP) must fit. Change the sentence when the memory changes.
		expect(megapixels).toBeGreaterThan(44);
		expect(megapixels).toBeLessThan(45);
		expect((7680 * 4320) / 1e6).toBeLessThan(megapixels);
	});
});
