import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { clampFrame, frameFromMediaTime, gopFrames, seekTime, timecode, trackTimescale } from './frames';

// The same cases the Rust domain tests read (D29), so the two implementations cannot drift.
interface FrameCase {
	num: number;
	den: number;
	gop_frames: number;
	timescale: number;
	ticks_per_frame: number;
	frames: { frame: number; start: number; start_ms: number; seek: number }[];
}
const fixture = JSON.parse(
	readFileSync(
		fileURLToPath(new URL('../../../../crates/domain/tests/fixtures/frame_cases.json', import.meta.url)),
		'utf8'
	)
) as { cases: FrameCase[] };

describe('frame maths from the shared fixture', () => {
	it('covers the rates the domain tests cover', () => {
		const rates = fixture.cases.map((c) => `${c.num}/${c.den}`);
		for (const want of ['24/1', '25/1', '30000/1001', '24000/1001', '60000/1001', '50/1']) {
			expect(rates).toContain(want);
		}
	});

	for (const c of fixture.cases) {
		const fps = { num: c.num, den: c.den };
		it(`${c.num}/${c.den}: start times, millisecond-rounded times and seeks`, () => {
			for (const p of c.frames) {
				expect(frameFromMediaTime(p.start, fps), `exact ${p.frame}`).toBe(p.frame);
				expect(frameFromMediaTime(p.start_ms, fps), `ms ${p.frame}`).toBe(p.frame);
				expect(seekTime(p.frame, fps), `seek ${p.frame}`).toBe(p.seek);
				// Seeking to a frame's centre and reading the time back lands on that frame.
				expect(frameFromMediaTime(seekTime(p.frame, fps) - 0.5 * (c.den / c.num), fps)).toBe(
					p.frame
				);
			}
		});
		it(`${c.num}/${c.den}: GOP and track timescale`, () => {
			expect(gopFrames(fps)).toBe(c.gop_frames);
			expect(trackTimescale(fps)).toEqual({ timescale: c.timescale, ticksPerFrame: c.ticks_per_frame });
		});
	}
});

describe('frameFromMediaTime', () => {
	it('treats negative and non-finite times as frame 0', () => {
		const fps = { num: 25, den: 1 };
		expect(frameFromMediaTime(-1, fps)).toBe(0);
		expect(frameFromMediaTime(Number.NaN, fps)).toBe(0);
		expect(frameFromMediaTime(Number.POSITIVE_INFINITY, fps)).toBe(0);
	});
});

describe('timecode', () => {
	it('is HH:MM:SS:FF for whole rates', () => {
		expect(timecode(0, { num: 25, den: 1 })).toBe('00:00:00:00');
		expect(timecode(1234, { num: 24, den: 1 })).toBe('00:00:51:10');
		expect(timecode(90_000, { num: 25, den: 1 })).toBe('01:00:00:00');
		expect(timecode(119, { num: 50, den: 1 })).toBe('00:00:02:19');
	});

	it('counts 23.976 at 24 frames per second, without dropping', () => {
		expect(timecode(1440, { num: 24000, den: 1001 })).toBe('00:01:00:00');
	});

	it('uses drop-frame with ; for 29.97', () => {
		const fps = { num: 30000, den: 1001 };
		expect(timecode(0, fps)).toBe('00:00:00;00');
		expect(timecode(1799, fps)).toBe('00:00:59;29');
		// Frame numbers 00 and 01 are skipped at the start of each minute...
		expect(timecode(1800, fps)).toBe('00:01:00;02');
		// ...except every tenth minute.
		expect(timecode(17_982, fps)).toBe('00:10:00;00');
		expect(timecode(107_892, fps)).toBe('01:00:00;00');
	});

	it('uses drop-frame with ; for 59.94', () => {
		const fps = { num: 60000, den: 1001 };
		expect(timecode(3600, fps)).toBe('00:01:00;04');
		expect(timecode(35_964, fps)).toBe('00:10:00;00');
	});
});

describe('clampFrame', () => {
	it('keeps a frame inside 0..frameCount-1', () => {
		expect(clampFrame(-3, 48)).toBe(0);
		expect(clampFrame(12, 48)).toBe(12);
		expect(clampFrame(48, 48)).toBe(47);
		expect(clampFrame(12.6, 48)).toBe(13);
		expect(clampFrame(Number.NaN, 48)).toBe(0);
		expect(clampFrame(5, 0)).toBe(0);
	});
});
