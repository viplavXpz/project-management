import { afterEach, describe, expect, it, vi } from 'vitest';
import { createExactFrames, gopStart, EXACT_TIMEOUT_MS, type DecodedFrame } from './exact-frame';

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
		const refuse = vi.fn(async () => ({ canDecode: async () => false, decode: async () => null, dispose() {} }));
		expect(await createExactFrames('https://x/v.mp4', { num: 24, den: 1 }, 48, { load: refuse })).toBeNull();
		const broken = vi.fn(async () => {
			throw new Error('network');
		});
		expect(await createExactFrames('https://x/v.mp4', { num: 24, den: 1 }, 48, { load: broken })).toBeNull();
		expect(EXACT_TIMEOUT_MS).toBe(1500);
	});
});

describe('stale_or_slow_decodes_never_paint (gate C-3)', () => {
	afterEach(() => {
		vi.unstubAllGlobals();
		vi.useRealTimers();
	});

	/** A decoded frame the test can tell apart by its name. */
	const frameOf = (name: string): DecodedFrame => ({ image: name as unknown as CanvasImageSource, width: 4, height: 4 });

	/** A source whose decodes the test resolves by hand, in any order. */
	function manualSource() {
		/** Resolvers of the decodes, in the order they were asked for. */
		const pending: ((v: DecodedFrame | null) => void)[] = [];
		return {
			pending,
			load: async () => ({
				canDecode: async () => true,
				decode: () =>
					new Promise<DecodedFrame | null>((resolve) => {
						pending.push(resolve);
					}),
				dispose() {}
			})
		};
	}

	it('paints only the latest request, even when an older decode finishes last', async () => {
		vi.stubGlobal('VideoDecoder', class {});
		const src = manualSource();
		const painted: string[] = [];
		const x = await createExactFrames('https://x/v.mp4', { num: 1, den: 1 }, 48, {
			load: src.load,
			paint: (frame) => {
				painted.push(frame.image as unknown as string);
				return true;
			}
		});
		const canvas = {} as HTMLCanvasElement;
		const first = x!.draw(3, canvas);
		const second = x!.draw(7, canvas);
		await vi.waitFor(() => expect(src.pending.length).toBe(2));
		// The newer frame decodes first and paints; the older one arrives after it.
		src.pending[1](frameOf('frame 7'));
		expect(await second).toBe(true);
		src.pending[0](frameOf('frame 3'));
		expect(await first).toBe(false);
		expect(painted).toEqual(['frame 7']);
	});

	it('never paints a decode that came back after the timeout', async () => {
		vi.stubGlobal('VideoDecoder', class {});
		vi.useFakeTimers();
		const src = manualSource();
		const painted: string[] = [];
		const x = await createExactFrames('https://x/v.mp4', { num: 1, den: 1 }, 48, {
			load: src.load,
			paint: (frame) => {
				painted.push(frame.image as unknown as string);
				return true;
			}
		});
		const slow = x!.draw(5, {} as HTMLCanvasElement);
		await vi.advanceTimersByTimeAsync(EXACT_TIMEOUT_MS + 10);
		expect(await slow).toBe(false);
		src.pending[0](frameOf('frame 5'));
		await vi.advanceTimersByTimeAsync(10);
		expect(painted).toEqual([]);
	});
});