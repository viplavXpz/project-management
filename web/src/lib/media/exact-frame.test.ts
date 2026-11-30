import { afterEach, describe, expect, it, vi } from 'vitest';
import { createExactFrames, gopStart, EXACT_TIMEOUT_MS } from './exact-frame';

describe('gop_start_for_frame', () => {
	it('finds the key frame a frame decodes from (GOP = round(fps / 2))', () => {
		const fps24 = { num: 24000, den: 1001 }; // GOP 12
		expect(gopStart(0, fps24)).toBe(0);
		expect(gopStart(11, fps24)).toBe(0);
		expect(gopStart(12, fps24)).toBe(12);
		expect(gopStart(46, fps24)).toBe(36);
		const fps25 = { num: 25, den: 1 }; // GOP 13
		expect(gopStart(25, fps25)).toBe(13);
		expect(gopStart(26, fps25)).toBe(26);
		expect(gopStart(-3, fps25)).toBe(0);
	});
});

describe('falls_back_without_videodecoder', () => {
	afterEach(() => vi.unstubAllGlobals());

	it('answers null when WebCodecs is missing, without loading the demuxer', async () => {
		vi.stubGlobal('VideoDecoder', undefined);
		const load = vi.fn();
		expect(await createExactFrames('https://x/v.mp4', { num: 24, den: 1 }, 48, { load })).toBeNull();
		expect(load).not.toHaveBeenCalled();
	});

	it('answers null when the track cannot be decoded, and when opening fails', async () => {
		vi.stubGlobal('VideoDecoder', class {});
		const refuse = vi.fn(async () => ({ canDecode: async () => false, draw: async () => false, dispose() {} }));
		expect(await createExactFrames('https://x/v.mp4', { num: 24, den: 1 }, 48, { load: refuse })).toBeNull();
		const broken = vi.fn(async () => {
			throw new Error('network');
		});
		expect(await createExactFrames('https://x/v.mp4', { num: 24, den: 1 }, 48, { load: broken })).toBeNull();
		expect(EXACT_TIMEOUT_MS).toBe(1500);
	});
});
