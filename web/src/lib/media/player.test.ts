import { describe, expect, it } from 'vitest';
import type { MediaSource, MediaSprite } from './types';
import {
	clampPan,
	fitScale,
	minZoom,
	frameAtPosition,
	frameLabel,
	frameValueText,
	imageKey,
	modelSources,
	msUntilNextMinute,
	useMobileModel,
	watermarkLines,
	needsFullRendition,
	pickQuality,
	playerKey,
	qualityLabel,
	rovingIndex,
	spriteTile,
	watermarkGrid,
	watermarkOffset,
	zoomAround,
	WATERMARK_ANGLE_DEG,
	WATERMARK_MAX_TILES
} from './player';

const fps24 = { num: 24, den: 1 };
const fps23976 = { num: 24000, den: 1001 };

const src = (rendition: string, width: number, height: number): MediaSource => ({
	rendition,
	width,
	height,
	url: `https://store.example/${rendition}`,
	bytes: 1,
	content_type: 'video/mp4'
});

describe('frame display', () => {
	it('reads frame, count and timecode', () => {
		// Counted from 1 for people (QA3-14): the last of 47 frames reads 47 / 47.
		expect(frameLabel(120, 2400, fps24)).toBe('Frame 121 / 2400 · 00:00:05:00');
		expect(frameLabel(0, 47, fps23976)).toBe('Frame 1 / 47 · 00:00:00:00');
		expect(frameLabel(46, 47, fps23976)).toBe('Frame 47 / 47 · 00:00:01:22');
	});

	it('gives the slider a spoken value with seconds', () => {
		expect(frameValueText(120, 2400, fps24)).toBe('Frame 121 of 2400, 5.0 seconds');
		// 24 frames at 23.976 fps is 1.001 s.
		expect(frameValueText(24, 47, fps23976)).toBe('Frame 25 of 47, 1.0 seconds');
	});
});

describe('player keys', () => {
	const k = (key: string, shiftKey = false) => playerKey({ key, shiftKey });
	it('maps the documented shortcuts', () => {
		expect(k(' ')).toEqual({ type: 'toggle' });
		expect(k('k')).toEqual({ type: 'toggle' });
		expect(k('K')).toEqual({ type: 'toggle' });
		expect(k('ArrowLeft')).toEqual({ type: 'step', frames: -1 });
		expect(k('ArrowRight')).toEqual({ type: 'step', frames: 1 });
		expect(k('ArrowLeft', true)).toEqual({ type: 'seconds', seconds: -1 });
		expect(k('ArrowRight', true)).toEqual({ type: 'seconds', seconds: 1 });
		expect(k('Home')).toEqual({ type: 'home' });
		expect(k('End')).toEqual({ type: 'end' });
	});
	it('stands back while Ctrl or Cmd is held (Ctrl K is Find)', () => {
		expect(playerKey({ key: 'k', shiftKey: false, ctrlKey: true })).toBeNull();
		expect(playerKey({ key: 'k', shiftKey: false, metaKey: true })).toBeNull();
		expect(playerKey({ key: ' ', shiftKey: false, ctrlKey: true })).toBeNull();
		expect(playerKey({ key: 'k', shiftKey: false, ctrlKey: false, metaKey: false })).toEqual({ type: 'toggle' });
	});
	it('ignores everything else', () => {
		expect(k('a')).toBeNull();
		expect(k('Enter')).toBeNull();
		expect(k('ArrowUp')).toBeNull();
	});
});

describe('quality', () => {
	const ladder = [src('video_2160', 3840, 2160), src('video_720', 1280, 720), src('video_1080', 1920, 1080)];

	it('labels the ladder', () => {
		expect(qualityLabel('video_720')).toBe('720p');
		expect(qualityLabel('video_1080')).toBe('1080p');
		expect(qualityLabel('video_2160')).toBe('4K');
	});

	it('starts at the largest source no wider than the viewport in device pixels', () => {
		const desktop = pickQuality(ladder, { viewportWidth: 1440, dpr: 2, phone: false });
		expect(desktop.options.map((s) => s.rendition)).toEqual(['video_720', 'video_1080', 'video_2160']);
		expect(desktop.initial?.rendition).toBe('video_1080');
		const big = pickQuality(ladder, { viewportWidth: 1920, dpr: 2, phone: false });
		expect(big.initial?.rendition).toBe('video_2160');
	});

	it('falls back to the smallest when every source is wider', () => {
		const tiny = pickQuality(ladder, { viewportWidth: 320, dpr: 1, phone: false });
		expect(tiny.initial?.rendition).toBe('video_720');
	});

	it('offers two options at most on phones', () => {
		const phone = pickQuality(ladder, { viewportWidth: 390, dpr: 3, phone: true });
		expect(phone.options.map((s) => s.rendition)).toEqual(['video_720', 'video_1080']);
		expect(phone.initial?.rendition).toBe('video_720');
	});

	it('with one copy there is nothing to choose, on a phone too (1080 only)', () => {
		const one = [src('video_1080', 1920, 1080)];
		const phone = pickQuality(one, { viewportWidth: 390, dpr: 3, phone: true });
		expect(phone.options).toHaveLength(1);
		expect(phone.initial?.rendition).toBe('video_1080');
		const desktop = pickQuality(one, { viewportWidth: 1440, dpr: 1, phone: false });
		expect(desktop.options).toHaveLength(1);
		expect(desktop.initial?.rendition).toBe('video_1080');
		// A small source stored as 720 is also a single copy.
		const small = pickQuality([src('video_720', 640, 360)], { viewportWidth: 1440, dpr: 1, phone: false });
		expect(small.options).toHaveLength(1);
	});

	it('ignores non-video sources and handles none', () => {
		const none = pickQuality([src('image_review', 10, 10)], { viewportWidth: 1000, dpr: 1, phone: false });
		expect(none.options).toEqual([]);
		expect(none.initial).toBeNull();
	});
});

describe('scrubber', () => {
	it('maps a pointer position to a frame', () => {
		expect(frameAtPosition(0, 200, 47)).toBe(0);
		expect(frameAtPosition(200, 200, 47)).toBe(46);
		expect(frameAtPosition(-10, 200, 47)).toBe(0);
		expect(frameAtPosition(100, 200, 47)).toBe(23);
		expect(frameAtPosition(50, 0, 47)).toBe(0);
	});

	it('finds the sprite tile in the stacked sheet', () => {
		const sprite: MediaSprite = {
			columns: 10,
			rows: 3,
			count: 25,
			every_frames: 24,
			sheets: ['https://store.example/sprite.jpg'],
			tile_width: 160,
			tile_height: 90
		};
		expect(spriteTile(0, sprite)).toEqual({
			url: 'https://store.example/sprite.jpg',
			x: 0,
			y: 0,
			width: 160,
			height: 90,
			sheetWidth: 1600,
			sheetHeight: 270
		});
		// Frame 24 × 12 = 288 → tile 12: column 2, row 1.
		expect(spriteTile(288, sprite)).toMatchObject({ x: 320, y: 90 });
		// Past the last tile: the last one (24: column 4, row 2).
		expect(spriteTile(100_000, sprite)).toMatchObject({ x: 640, y: 180 });
		expect(spriteTile(5, { ...sprite, sheets: [] })).toBeNull();
	});
});

describe('image viewer maths', () => {
	it('fits the image inside the box, scaling small images up to it (QA3-11)', () => {
		expect(fitScale(1000, 500, 3000, 2000)).toBeCloseTo(0.25);
		expect(fitScale(1000, 1000, 48, 40)).toBeCloseTo(1000 / 48);
		expect(fitScale(960, 800, 48, 40)).toBeCloseTo(20);
	});

	it('lets zoom out reach actual size when fit scales up, and no further than fit otherwise', () => {
		expect(minZoom(0.25)).toBe(1);
		expect(minZoom(1)).toBe(1);
		expect(minZoom(20)).toBeCloseTo(0.05);
	});

	it('loads the full rendition only when zoomed above fit', () => {
		expect(needsFullRendition(1)).toBe(false);
		expect(needsFullRendition(1.25)).toBe(true);
	});

	it('zooms around a point, keeping it under the pointer', () => {
		// Image pixel under (100, 50) at scale 1, pan 0: (100, 50). After scale 2 it must still be there.
		const next = zoomAround({ x: 0, y: 0, scale: 1 }, 2, 100, 50);
		expect(next).toEqual({ x: -100, y: -50, scale: 2 });
	});

	it('keeps a zoomed image covering the box and centres a smaller one', () => {
		// Image 2000×1000 at scale 1 in a 1000×500 box: x in [-1000, 0], y in [-500, 0].
		expect(clampPan(100, 100, 1, 1000, 500, 2000, 1000)).toEqual({ x: 0, y: 0 });
		expect(clampPan(-5000, -5000, 1, 1000, 500, 2000, 1000)).toEqual({ x: -1000, y: -500 });
		// Smaller than the box: centred.
		expect(clampPan(-30, 70, 0.25, 1000, 500, 2000, 1000)).toEqual({ x: 250, y: 125 });
	});

	it('maps the image keys', () => {
		expect(imageKey('+')).toEqual({ type: 'zoom', factor: 1.25 });
		expect(imageKey('=')).toEqual({ type: 'zoom', factor: 1.25 });
		expect(imageKey('-')).toEqual({ type: 'zoom', factor: 0.8 });
		expect(imageKey('0')).toEqual({ type: 'fit' });
		expect(imageKey('ArrowLeft')).toEqual({ type: 'pan', dx: 1, dy: 0 });
		expect(imageKey('ArrowDown')).toEqual({ type: 'pan', dx: 0, dy: -1 });
		expect(imageKey('x')).toBeNull();
	});
});

describe('watermark', () => {
	it('moves between distinct positions and comes back', () => {
		const seen = new Set<string>();
		for (let t = 0; t < 4; t++) seen.add(JSON.stringify(watermarkOffset(t)));
		expect(seen.size).toBe(4);
		expect(watermarkOffset(4)).toEqual(watermarkOffset(0));
	});

	it('waits until the next whole minute', () => {
		expect(msUntilNextMinute(Date.UTC(2026, 10, 30, 10, 0, 0, 0))).toBe(60_000);
		expect(msUntilNextMinute(Date.UTC(2026, 10, 30, 10, 0, 59, 500))).toBe(500);
	});
});

describe('filmstrip roving focus', () => {
	it('moves with the arrows both ways and wraps at the ends only with Home/End', () => {
		expect(rovingIndex('ArrowRight', 0, 3)).toBe(1);
		expect(rovingIndex('ArrowDown', 1, 3)).toBe(2);
		expect(rovingIndex('ArrowRight', 2, 3)).toBe(2);
		expect(rovingIndex('ArrowLeft', 0, 3)).toBe(0);
		expect(rovingIndex('ArrowUp', 2, 3)).toBe(1);
		expect(rovingIndex('Home', 2, 3)).toBe(0);
		expect(rovingIndex('End', 0, 3)).toBe(2);
		expect(rovingIndex('a', 0, 3)).toBeNull();
	});
});

describe('3D sources', () => {
	const sources = [
		{ ...src('glb_web', 0, 0), url: 'https://s/web.glb' },
		{ ...src('glb_mobile', 0, 0), url: 'https://s/mobile.glb' }
	];
	it('finds the web and mobile models', () => {
		expect(modelSources(sources)).toEqual({ src: 'https://s/web.glb', mobileSrc: 'https://s/mobile.glb' });
		expect(modelSources([sources[1]])).toEqual({ src: 'https://s/mobile.glb', mobileSrc: null });
		expect(modelSources([])).toBeNull();
	});
});

describe('3D model choice', () => {
	it('uses the mobile model on narrow screens or low memory', () => {
		expect(useMobileModel({ narrow: true, deviceMemory: 8 })).toBe(true);
		expect(useMobileModel({ narrow: false, deviceMemory: 4 })).toBe(true);
		expect(useMobileModel({ narrow: false, deviceMemory: 8 })).toBe(false);
		// Browsers without the Device Memory API (Safari, Firefox) are judged by width alone.
		expect(useMobileModel({ narrow: false, deviceMemory: undefined })).toBe(false);
	});
});

describe('watermark tiling (QA3-4, F-11)', () => {
	/** Every corner of the stage, seen in the rotated layer's axes, lies inside the layer with
	 *  room for the movement (up to one tile each way). */
	function covers(w: number, h: number): boolean {
		const g = watermarkGrid(w, h);
		const a = (WATERMARK_ANGLE_DEG * Math.PI) / 180;
		return [
			[-w / 2, -h / 2],
			[w / 2, -h / 2],
			[-w / 2, h / 2],
			[w / 2, h / 2]
		].every(([x, y]) => {
			// The layer is rotated by −30° about the stage centre: undo it for the corner.
			const lx = x * Math.cos(a) - y * Math.sin(a);
			const ly = x * Math.sin(a) + y * Math.cos(a);
			return Math.abs(lx) <= g.layerW / 2 - g.tileW && Math.abs(ly) <= g.layerH / 2 - g.tileH;
		});
	}

	it('covers every stage shape, from a phone to a 4K fullscreen and a wide, short strip', () => {
		for (const [w, h] of [
			[343, 400],
			[375, 260],
			[320, 640],
			[1280, 720],
			[1920, 1080],
			[3840, 2160],
			[3840, 400],
			[400, 2000]
		]) {
			expect(covers(w, h), `${w}×${h}`).toBe(true);
		}
	});

	it('keeps a phone as densely covered as a desktop: tiles scale with the stage', () => {
		const phone = watermarkGrid(343, 400);
		const desktop = watermarkGrid(1280, 720);
		// At least two tiles across the stage width and three down its height, on both.
		for (const [g, w, h] of [
			[phone, 343, 400],
			[desktop, 1280, 720]
		] as const) {
			expect(w / g.tileW).toBeGreaterThanOrEqual(2);
			expect(h / g.tileH).toBeGreaterThanOrEqual(3);
		}
		expect(phone.tileW).toBeLessThan(desktop.tileW);
		expect(phone.tileH * 2).toBe(phone.tileW);
	});

	it('never makes more tiles than the cap, growing them instead at 4K', () => {
		const g = watermarkGrid(3840, 2160);
		expect(g.count).toBeLessThanOrEqual(WATERMARK_MAX_TILES);
		expect(g.count).toBe(g.cols * g.rows);
		expect(watermarkGrid(0, 0).count).toBeGreaterThan(0);
	});
});

describe('watermark text', () => {
	const when = new Date(Date.UTC(2026, 10, 30, 14, 5));
	it('adds the preview note and the viewing time to the server lines', () => {
		const view = { enabled: true, lines: ['Lena', 'lena@xperie.nz', 'Kestrel Films: Alpha'] };
		expect(watermarkLines(view, when, 'UTC')).toEqual([
			'Lena',
			'lena@xperie.nz',
			'Kestrel Films: Alpha',
			'30 Nov 2026, 14:05 UTC'
		]);
		expect(watermarkLines({ ...view, previewing_as: 'Riya' }, when, 'UTC')).toEqual([
			'Lena',
			'lena@xperie.nz',
			'Kestrel Films: Alpha',
			'(previewing as Riya)',
			'30 Nov 2026, 14:05 UTC'
		]);
	});
});
