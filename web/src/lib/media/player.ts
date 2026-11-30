/**
 * Pure logic of the players (Task 17), kept out of the components so it is unit-tested in Node:
 * frame labels, keyboard maps, quality choice, sprite tiles, image zoom and pan, watermark
 * text and movement, filmstrip focus and the 3D model choice. No DOM, no `$app/*`.
 */
import { timecode, type Fps } from './frames';
import type { MediaSource, MediaSprite, WatermarkView } from './types';

// ---- Video --------------------------------------------------------------------------------

/** "Frame 120 / 2400 · 00:00:05:00" (frames count from 0, like the timecode). */
export function frameLabel(frame: number, frameCount: number, fps: Fps): string {
	return `Frame ${frame} / ${frameCount} · ${timecode(frame, fps)}`;
}

/** The scrubber's spoken value: "Frame 120 of 2400, 5.0 seconds". */
export function frameValueText(frame: number, frameCount: number, fps: Fps): string {
	const seconds = (frame * fps.den) / fps.num;
	return `Frame ${frame} of ${frameCount}, ${seconds.toFixed(1)} seconds`;
}

export type PlayerAction =
	| { type: 'toggle' }
	| { type: 'step'; frames: number }
	| { type: 'seconds'; seconds: number }
	| { type: 'home' }
	| { type: 'end' };

/** The video player's shortcuts: Space/K, ← →, Shift+← →, Home, End. */
export function playerKey(e: { key: string; shiftKey: boolean }): PlayerAction | null {
	switch (e.key) {
		case ' ':
		case 'k':
		case 'K':
			return { type: 'toggle' };
		case 'ArrowLeft':
			return e.shiftKey ? { type: 'seconds', seconds: -1 } : { type: 'step', frames: -1 };
		case 'ArrowRight':
			return e.shiftKey ? { type: 'seconds', seconds: 1 } : { type: 'step', frames: 1 };
		case 'Home':
			return { type: 'home' };
		case 'End':
			return { type: 'end' };
		default:
			return null;
	}
}

/** The keyboard shortcuts as the "Keyboard shortcuts" disclosure lists them. */
export const VIDEO_SHORTCUTS: ReadonlyArray<[string, string]> = [
	['Space or K', 'Play or pause'],
	['← / →', 'Previous or next frame'],
	['Shift + ← / →', 'Back or forward one second'],
	['Home / End', 'First or last frame']
];

const QUALITY_LABELS: Record<string, string> = {
	video_720: '720p',
	video_1080: '1080p',
	video_2160: '4K'
};

export function qualityLabel(rendition: string): string {
	return QUALITY_LABELS[rendition] ?? rendition.replace(/^video_/, '') + 'p';
}

/**
 * The video sources a quality menu offers (smallest first; two at most on phones) and the one
 * to start with: the largest no wider than the viewport in device pixels, else the smallest.
 */
export function pickQuality(
	sources: MediaSource[],
	env: { viewportWidth: number; dpr: number; phone: boolean }
): { options: MediaSource[]; initial: MediaSource | null } {
	const videos = sources
		.filter((s) => s.rendition.startsWith('video_'))
		.sort((a, b) => (a.width ?? 0) - (b.width ?? 0));
	const options = env.phone ? videos.slice(0, 2) : videos;
	const limit = env.viewportWidth * Math.max(1, env.dpr);
	const fitting = options.filter((s) => (s.width ?? 0) <= limit);
	return { options, initial: fitting.at(-1) ?? options[0] ?? null };
}

/** The frame under a pointer at `x` of a track `width` pixels wide. */
export function frameAtPosition(x: number, width: number, frameCount: number): number {
	if (!(width > 0) || !(frameCount > 0)) return 0;
	const ratio = Math.min(1, Math.max(0, x / width));
	return Math.round(ratio * (frameCount - 1));
}

export interface SpriteTile {
	url: string;
	x: number;
	y: number;
	width: number;
	height: number;
	sheetWidth: number;
	sheetHeight: number;
}

/** Where the thumbnail of `frame` sits in the sprite (one stacked sheet: tile i at column i % columns). */
export function spriteTile(frame: number, sprite: MediaSprite): SpriteTile | null {
	if (sprite.sheets.length === 0 || sprite.count <= 0 || sprite.columns <= 0) return null;
	const index = Math.min(sprite.count - 1, Math.max(0, Math.floor(frame / Math.max(1, sprite.every_frames))));
	const perSheet = sprite.columns * Math.max(1, sprite.rows);
	const sheet = Math.min(sprite.sheets.length - 1, Math.floor(index / perSheet));
	const local = index - sheet * perSheet;
	return {
		url: sprite.sheets[sheet],
		x: (local % sprite.columns) * sprite.tile_width,
		y: Math.floor(local / sprite.columns) * sprite.tile_height,
		width: sprite.tile_width,
		height: sprite.tile_height,
		sheetWidth: sprite.columns * sprite.tile_width,
		sheetHeight: Math.max(1, sprite.rows) * sprite.tile_height
	};
}

// ---- Images -------------------------------------------------------------------------------

/** The scale that fits an image inside a box, never above its natural size. */
export function fitScale(boxW: number, boxH: number, imgW: number, imgH: number): number {
	if (!(imgW > 0) || !(imgH > 0) || !(boxW > 0) || !(boxH > 0)) return 1;
	return Math.min(1, boxW / imgW, boxH / imgH);
}

/** Zoom (relative to fit) above which the review rendition is too small and `image_full` loads. */
export function needsFullRendition(zoom: number): boolean {
	return zoom > 1;
}

export interface View {
	x: number;
	y: number;
	scale: number;
}

/** Change the scale so the image point under (px, py) stays under it. */
export function zoomAround(view: View, scale: number, px: number, py: number): View {
	const ix = (px - view.x) / view.scale;
	const iy = (py - view.y) / view.scale;
	return { x: px - ix * scale, y: py - iy * scale, scale };
}

/** Keep a zoomed image covering the box on each axis; centre it on an axis where it is smaller. */
export function clampPan(
	x: number,
	y: number,
	scale: number,
	boxW: number,
	boxH: number,
	imgW: number,
	imgH: number
): { x: number; y: number } {
	const axis = (v: number, box: number, size: number) => {
		const shown = size * scale;
		if (shown <= box) return (box - shown) / 2;
		return Math.min(0, Math.max(box - shown, v));
	};
	return { x: axis(x, boxW, imgW), y: axis(y, boxH, imgH) };
}

export type ImageAction =
	| { type: 'zoom'; factor: number }
	| { type: 'fit' }
	| { type: 'pan'; dx: number; dy: number };

/** The image viewer's keys: + − zoom, 0 fit, arrows pan (the arrow shows where you look). */
export function imageKey(key: string): ImageAction | null {
	switch (key) {
		case '+':
		case '=':
			return { type: 'zoom', factor: 1.25 };
		case '-':
		case '_':
			return { type: 'zoom', factor: 0.8 };
		case '0':
			return { type: 'fit' };
		case 'ArrowLeft':
			return { type: 'pan', dx: 1, dy: 0 };
		case 'ArrowRight':
			return { type: 'pan', dx: -1, dy: 0 };
		case 'ArrowUp':
			return { type: 'pan', dx: 0, dy: 1 };
		case 'ArrowDown':
			return { type: 'pan', dx: 0, dy: -1 };
		default:
			return null;
	}
}

// ---- Watermark ----------------------------------------------------------------------------

/** How often the watermark moves, and how often its time is refreshed. */
export const WATERMARK_MOVE_MS = 30_000;

const OFFSETS: ReadonlyArray<{ x: number; y: number }> = [
	{ x: 0, y: 0 },
	{ x: 37, y: 21 },
	{ x: 13, y: 53 },
	{ x: 61, y: 9 }
];

/** The tile offset (percent of one tile) at move number `tick`; four positions in turn. */
export function watermarkOffset(tick: number): { x: number; y: number } {
	return OFFSETS[((Math.floor(tick) % OFFSETS.length) + OFFSETS.length) % OFFSETS.length];
}

/** Milliseconds until the next whole minute (a full minute when exactly on one). */
export function msUntilNextMinute(now: number): number {
	const rest = now % 60_000;
	return 60_000 - rest;
}

/** The viewing time as the watermark shows it: "30 Nov 2026, 14:05". */
export function formatViewingTime(when: Date, timeZone?: string): string {
	const parts = new Intl.DateTimeFormat('en-GB', {
		day: 'numeric',
		month: 'short',
		year: 'numeric',
		hour: '2-digit',
		minute: '2-digit',
		hourCycle: 'h23',
		timeZone
	}).formatToParts(when);
	const get = (t: string) => parts.find((p) => p.type === t)?.value ?? '';
	return `${get('day')} ${get('month')} ${get('year')}, ${get('hour')}:${get('minute')}`;
}

/** The server's lines (name, email or phone, "Company: Project"), the preview note, and the time. */
export function watermarkLines(view: WatermarkView, when: Date, timeZone?: string): string[] {
	const lines = [...view.lines];
	if (view.previewing_as) lines.push(`(previewing as ${view.previewing_as})`);
	lines.push(formatViewingTime(when, timeZone));
	return lines;
}

// ---- Filmstrip ----------------------------------------------------------------------------

/** The index a roving-focus key moves to (arrows in both axes, Home, End), or null. */
export function rovingIndex(key: string, index: number, count: number): number | null {
	if (count <= 0) return null;
	switch (key) {
		case 'ArrowRight':
		case 'ArrowDown':
			return Math.min(count - 1, index + 1);
		case 'ArrowLeft':
		case 'ArrowUp':
			return Math.max(0, index - 1);
		case 'Home':
			return 0;
		case 'End':
			return count - 1;
		default:
			return null;
	}
}

// ---- 3D -----------------------------------------------------------------------------------

/** The web and mobile models of a manifest (the mobile one alone if that is all there is). */
export function modelSources(sources: MediaSource[]): { src: string; mobileSrc: string | null } | null {
	const web = sources.find((s) => s.rendition === 'glb_web');
	const mobile = sources.find((s) => s.rendition === 'glb_mobile');
	if (web) return { src: web.url, mobileSrc: mobile?.url ?? null };
	if (mobile) return { src: mobile.url, mobileSrc: null };
	return null;
}

/** `glb_mobile` on phone-width screens or devices reporting 4 GB of memory or less. */
export function useMobileModel(env: { narrow: boolean; deviceMemory: number | undefined }): boolean {
	return env.narrow || (env.deviceMemory !== undefined && env.deviceMemory <= 4);
}
