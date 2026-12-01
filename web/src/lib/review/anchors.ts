/**
 * Anchor maths for the annotation layer (D11): pointer pixels to normalised coordinates of the
 * oriented frame and back, through the letterbox of `object-fit: contain` and the still viewer's
 * zoom and pan; rectangles from a drag; keyboard nudges; and the server's anchor rules
 * (`domain::review::validate_anchor`), checked against the shared fixture
 * `crates/domain/tests/fixtures/anchor_cases.json` so the browser and the server agree.
 */

/** Where the media's pixels are drawn, in the overlay's own CSS pixels. */
export interface ContentBox {
	left: number;
	top: number;
	width: number;
	height: number;
}

/** The still viewer's transform: translate, then scale (`media/player.ts` View). */
export interface View {
	x: number;
	y: number;
	scale: number;
}

export interface Norm {
	x: number;
	y: number;
}

export interface NormRect {
	x: number;
	y: number;
	w: number;
	h: number;
}

/** A drag shorter than this (CSS pixels) is a click: it places a point, not a rectangle. */
export const DRAG_THRESHOLD_PX = 6;
/** The smallest rectangle side, normalised (a keyboard-sized rectangle never vanishes). */
export const MIN_RECT = 0.01;

/** The content box of media `mediaW × mediaH` drawn with `object-fit: contain` in a `boxW × boxH` box. */
export function containBox(boxW: number, boxH: number, mediaW: number, mediaH: number): ContentBox {
	if (!(boxW > 0 && boxH > 0 && mediaW > 0 && mediaH > 0)) return { left: 0, top: 0, width: boxW, height: boxH };
	const scale = Math.min(boxW / mediaW, boxH / mediaH);
	const width = mediaW * scale;
	const height = mediaH * scale;
	return { left: (boxW - width) / 2, top: (boxH - height) / 2, width, height };
}

/** `box` with the still viewer's zoom and pan applied (the box is the image at scale 1, at 0,0). */
export function applyView(box: ContentBox, view?: View): ContentBox {
	if (!view) return box;
	return {
		left: box.left + view.x,
		top: box.top + view.y,
		width: box.width * view.scale,
		height: box.height * view.scale
	};
}

const clamp01 = (v: number) => Math.min(1, Math.max(0, v));

/** The normalised point under `(px, py)`, or null when it is outside the picture (the letterbox). */
export function toNorm(px: number, py: number, box: ContentBox, view?: View): Norm | null {
	const b = applyView(box, view);
	if (!(b.width > 0 && b.height > 0)) return null;
	const x = (px - b.left) / b.width;
	const y = (py - b.top) / b.height;
	if (!(x >= 0 && x <= 1 && y >= 0 && y <= 1)) return null;
	return { x, y };
}

/** `toNorm`, clamped to the picture's edge instead of refusing (for drags that leave it). */
export function toNormClamped(px: number, py: number, box: ContentBox, view?: View): Norm {
	const b = applyView(box, view);
	return {
		x: clamp01(b.width > 0 ? (px - b.left) / b.width : 0),
		y: clamp01(b.height > 0 ? (py - b.top) / b.height : 0)
	};
}

/** Where a normalised point is drawn, in overlay pixels. */
export function fromNorm(n: Norm, box: ContentBox, view?: View): { x: number; y: number } {
	const b = applyView(box, view);
	return { x: b.left + n.x * b.width, y: b.top + n.y * b.height };
}

/** The rectangle between two corners, whichever way the drag went. */
export function rectFromDrag(a: Norm, b: Norm): NormRect {
	const x = clamp01(Math.min(a.x, b.x));
	const y = clamp01(Math.min(a.y, b.y));
	return clampRect({ x, y, w: Math.abs(a.x - b.x), h: Math.abs(a.y - b.y) });
}

/** A rectangle kept inside the frame with at least `MIN_RECT` per side. */
export function clampRect(r: NormRect): NormRect {
	const w = Math.min(1, Math.max(MIN_RECT, Number.isFinite(r.w) ? r.w : MIN_RECT));
	const h = Math.min(1, Math.max(MIN_RECT, Number.isFinite(r.h) ? r.h : MIN_RECT));
	const x = Math.min(1 - w, Math.max(0, Number.isFinite(r.x) ? r.x : 0));
	const y = Math.min(1 - h, Math.max(0, Number.isFinite(r.y) ? r.y : 0));
	return { x, y, w, h };
}

const STEP = 0.01;
const BIG_STEP = 0.1;

function arrow(key: string): { dx: number; dy: number } | null {
	switch (key) {
		case 'ArrowLeft':
			return { dx: -1, dy: 0 };
		case 'ArrowRight':
			return { dx: 1, dy: 0 };
		case 'ArrowUp':
			return { dx: 0, dy: -1 };
		case 'ArrowDown':
			return { dx: 0, dy: 1 };
		default:
			return null;
	}
}

/**
 * The keyboard crosshair: arrows move a point (or a rectangle) by 1 % of the frame, 10 % with
 * Shift; in sizing mode they grow or shrink the rectangle instead. Always stays in the frame.
 */
export function nudge<T extends Norm | NormRect>(mark: T, key: string, shift: boolean, sizing = false): T {
	const a = arrow(key);
	if (!a) return mark;
	const d = shift ? BIG_STEP : STEP;
	if ('w' in mark) {
		const r = mark as NormRect;
		const next = sizing
			? { ...r, w: r.w + a.dx * d, h: r.h + a.dy * d }
			: { ...r, x: r.x + a.dx * d, y: r.y + a.dy * d };
		return clampRect(next) as T;
	}
	return { x: clamp01(mark.x + a.dx * d), y: clamp01(mark.y + a.dy * d) } as T;
}

/** A rounded percentage for announcements ("42 % across"). */
export function percent(v: number): number {
	return Math.round(v * 100);
}

// ---------------------------------------------------------------------------------------------
// The server's anchor rules (domain::review::validate_anchor), for an early, local answer.
// ---------------------------------------------------------------------------------------------

export interface FileFacts {
	kind: 'video' | 'image' | 'model' | 'document';
	frame_count: number | null;
	/** The file's `glb_web` rendition ids (current and superseded). */
	glb_web: string[];
}

export interface PinLike {
	rendition_id?: string;
	mesh_path?: string;
	face_index?: number | null;
	local_point?: number[];
	normal?: number[] | null;
	eye?: number[];
	target?: number[];
	fov?: number;
	render_mode?: string;
	lighting?: string;
	exposure?: number;
	approximate?: boolean;
}

export interface AnchorLike {
	kind: 'whole' | 'point' | 'rect' | 'pin';
	x?: number | null;
	y?: number | null;
	w?: number | null;
	h?: number | null;
	frame?: number | null;
	range?: number[] | null;
	pin?: PinLike | null;
}

const finite = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);
const unit = (v: unknown) => finite(v) && v >= 0 && v <= 1;
const EDGE = 1e-9;
const MAX_COORD = 1e6;
const coord = (v: unknown) =>
	Array.isArray(v) && v.length === 3 && v.every((c) => finite(c) && Math.abs(c) <= MAX_COORD);
// eslint-disable-next-line no-control-regex
const CONTROL = /[\u0000-\u001f\u007f-\u009f]/;

/** A pin's own fields (`domain::review::validate_pin`): `bad_pin` or null. */
export function pinProblem(p: PinLike): 'bad_pin' | null {
	const path = p.mesh_path ?? '';
	const chars = [...path].length;
	const ok =
		chars >= 1 &&
		chars <= 512 &&
		!CONTROL.test(path) &&
		coord(p.local_point) &&
		(p.normal == null || coord(p.normal)) &&
		coord(p.eye) &&
		coord(p.target) &&
		finite(p.fov) &&
		p.fov >= 1 &&
		p.fov <= 179 &&
		finite(p.exposure) &&
		p.exposure >= 0.25 &&
		p.exposure <= 4 &&
		!(p.approximate && p.face_index != null);
	return ok ? null : 'bad_pin';
}

/** The code the server would answer for this anchor on this file, or `'ok'`. */
export function validateAnchor(f: FileFacts, a: AnchorLike): string {
	const video = f.kind === 'video';
	const media = f.kind === 'video' || f.kind === 'image';
	switch (a.kind) {
		case 'whole':
			break;
		case 'point':
			if (!media) return 'mark_needs_media';
			if (!(unit(a.x) && unit(a.y))) return 'bad_anchor';
			break;
		case 'rect': {
			if (!media) return 'mark_needs_media';
			const { x, y, w, h } = a;
			if (!(finite(x) && finite(y) && finite(w) && finite(h))) return 'bad_anchor';
			if (!(x >= 0 && y >= 0 && w > 0 && h > 0 && x + w <= 1 + EDGE && y + h <= 1 + EDGE)) return 'bad_anchor';
			break;
		}
		case 'pin': {
			if (!a.pin) return 'bad_pin';
			if (f.kind !== 'model') return 'pin_needs_model';
			if (pinProblem(a.pin)) return 'bad_pin';
			if (!f.glb_web.includes(a.pin.rendition_id ?? '')) return 'unknown_rendition';
			break;
		}
	}
	if (video) {
		if (a.frame == null) return 'frame_required';
		const count = f.frame_count ?? 0;
		if (a.frame >= count) return 'frame_out_of_range';
		if (a.range) {
			const [s, e] = a.range;
			if (!(s <= a.frame && a.frame <= e && e < count)) return 'bad_range';
		}
	} else {
		if (a.frame != null) return 'bad_anchor';
		if (a.range != null) return 'bad_range';
	}
	return 'ok';
}
