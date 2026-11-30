import { describe, expect, it } from 'vitest';
import { FILE_FAILED_FALLBACK, FILE_FAILURE_TEXT, flagSentences } from '$lib/admin/errors';
import {
	downloadPath,
	finalStatusText,
	jobKindLabel,
	kindLabel,
	releaseBlocker,
	splitJobError,
	thumbnailSource
} from './files';

describe('finalStatusText', () => {
	it('names a verified master as checked with SHA-256', () => {
		expect(finalStatusText('ready', null)).toBe('Checked (SHA-256)');
	});
	it('says a corrupt master must be uploaded again', () => {
		expect(finalStatusText('corrupt', null)).toMatch(/upload it again/i);
	});
	it('shows uploading and checking states in words', () => {
		expect(finalStatusText('uploading', null)).toBe('Uploading');
		expect(finalStatusText('uploaded', null)).toBe('Checking');
		expect(finalStatusText('processing', null)).toBe('Checking');
	});
	it('gives a reason for a failure', () => {
		expect(finalStatusText('failed', 'tool_failed')).toMatch(/^Failed/);
	});
	it('uses the same failure sentences as the versions page (P-12)', () => {
		expect(finalStatusText('failed', 'psd_no_composite')).toBe(`Failed: ${FILE_FAILURE_TEXT.psd_no_composite}`);
		expect(finalStatusText('failed', 'never_heard_of')).toBe(`Failed: ${FILE_FAILED_FALLBACK}`);
	});
});

describe('flag sentences (P-12)', () => {
	it('words every known flag and never shows a raw code', () => {
		const out = flagSentences(['vfr_source', 'approximate_colour', 'thumbnail_failed', 'reprocess_failed', 'odd_new_flag']);
		expect(out).toHaveLength(5);
		for (const s of out) expect(s).not.toMatch(/_/);
		expect(flagSentences(['x_one', 'x_two'])).toHaveLength(1);
	});
});

describe('releaseBlocker', () => {
	it('blocks an empty version', () => {
		expect(releaseBlocker([])).toMatch(/add at least one/i);
	});
	it('blocks while any master is not checked', () => {
		expect(releaseBlocker([{ status: 'ready' }, { status: 'processing' }])).toMatch(/still/i);
	});
	it('allows release when every master is checked', () => {
		expect(releaseBlocker([{ status: 'ready' }, { status: 'ready' }])).toBeNull();
	});
});

describe('labels', () => {
	it('words media kinds', () => {
		expect(kindLabel('video')).toBe('Video');
		expect(kindLabel('model')).toBe('3D model');
		expect(kindLabel('document')).toBe('Document');
	});
	it('words job kinds and falls back to the raw kind', () => {
		expect(jobKindLabel('process_final')).toBe('Check final master');
		expect(jobKindLabel('something_new')).toBe('something_new');
	});
});

describe('splitJobError', () => {
	it('splits `code: detail`', () => {
		expect(splitJobError('tool_failed: vips exited with 1')).toEqual({ code: 'tool_failed', detail: 'vips exited with 1' });
	});
	it('keeps text without a code as detail', () => {
		expect(splitJobError('it broke')).toEqual({ code: null, detail: 'it broke' });
		expect(splitJobError(null)).toEqual({ code: null, detail: '' });
	});
});

describe('downloadPath', () => {
	it('encodes both ids', () => {
		expect(downloadPath('p/1', 'f 2')).toBe('/api/projects/p%2F1/files/f%202/download');
	});
});

describe('thumbnailSource', () => {
	it('prefers the thumbnail rendition, then the poster, then the narrowest image source', () => {
		expect(
			thumbnailSource({
				poster: { url: 'p' },
				sources: [{ rendition: 'image_thumb', url: 't', content_type: 'image/webp', width: 400 }]
			})
		).toBe('t');
		expect(thumbnailSource({ poster: { url: 'p' }, sources: [] })).toBe('p');
		expect(
			thumbnailSource({
				sources: [
					{ url: 'big', content_type: 'image/webp', width: 2000 },
					{ url: 'small', content_type: 'image/webp', width: 400 },
					{ url: 'vid', content_type: 'video/mp4', width: 100 }
				]
			})
		).toBe('small');
		expect(thumbnailSource({ sources: [] })).toBeNull();
	});
});
