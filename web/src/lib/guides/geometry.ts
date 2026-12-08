/**
 * Where a walk-through draws its clear window, its note and its arrow (AI helper design 5.4).
 * Pure maths on numbers, so it is tested without a browser; Overlay.svelte measures and draws.
 */

export interface Rect {
	x: number;
	y: number;
	w: number;
	h: number;
}

export interface Point {
	x: number;
	y: number;
}

export type Side = 'above' | 'below' | 'left' | 'right';

export interface Cutout {
	/** The clear window round the target. */
	hole: Rect;
	/** The note's top-left corner, its width, and which side of the target it is on. */
	note: { x: number; y: number; w: number; side: Side };
	/** From the note's edge to the hole's edge. */
	arrow: { from: Point; to: Point };
}

/** The note keeps this far from every edge of the screen. */
export const MARGIN = 16;
/** Room between the hole and the note, for the arrow. */
export const GAP = 16;
/** The note's width on a desktop or tablet, and the height assumed until it is measured. */
export const NOTE_W = 360;
export const NOTE_H = 180;
/** Narrower than this is a phone: the note is a sheet at the bottom. */
export const PHONE = 768;
/** The arrow starts at least this far in from the note's corners. */
const INSET = 16;

/** The part of a `DOMRect` that is used. */
export interface Box {
	left: number;
	top: number;
	width: number;
	height: number;
}

const clamp = (v: number, lo: number, hi: number) => Math.min(Math.max(v, lo), Math.max(lo, hi));

export function cutout(
	target: Box,
	viewport: { w: number; h: number },
	pad = 8,
	size: { w: number; h: number } = { w: NOTE_W, h: NOTE_H }
): Cutout {
	const hole: Rect = { x: target.left - pad, y: target.top - pad, w: target.width + 2 * pad, h: target.height + 2 * pad };
	const cx = hole.x + hole.w / 2;
	const cy = hole.y + hole.h / 2;
	const { w: vw, h: vh } = viewport;
	const noteH = size.h;

	// Phone: a sheet across the bottom, the arrow pointing up to the target. A target the sheet
	// would cover (a bar fixed to the bottom of the screen cannot scroll out of its way) gets the
	// sheet across the top instead, the arrow pointing down.
	if (vw < PHONE) {
		const w = vw - 2 * MARGIN;
		const bottom = vh - MARGIN - noteH;
		const x0 = MARGIN;
		const covered = hole.y + hole.h > bottom - GAP / 2;
		if (covered && hole.y >= MARGIN + noteH + GAP / 2) {
			const x = clamp(cx, x0 + INSET, x0 + w - INSET);
			const y = MARGIN;
			return { hole, note: { x: x0, y, w, side: 'above' as const }, arrow: { from: { x, y: y + noteH }, to: { x: cx, y: hole.y } } };
		}
		const note = { x: x0, y: bottom, w, side: 'below' as const };
		const x = clamp(cx, note.x + INSET, note.x + w - INSET);
		return { hole, note, arrow: { from: { x, y: note.y }, to: { x: cx, y: hole.y + hole.h } } };
	}

	const w = Math.min(size.w, vw - 2 * MARGIN);
	const below = hole.y + hole.h + GAP;
	const above = hole.y - GAP - noteH;
	const right = hole.x + hole.w + GAP;
	const left = hole.x - GAP - w;

	let side: Side;
	let x: number;
	let y: number;
	if (below + noteH <= vh - MARGIN) {
		side = 'below';
		[x, y] = [cx - w / 2, below];
	} else if (above >= MARGIN) {
		side = 'above';
		[x, y] = [cx - w / 2, above];
	} else if (right + w <= vw - MARGIN) {
		side = 'right';
		[x, y] = [right, cy - noteH / 2];
	} else if (left >= MARGIN) {
		side = 'left';
		[x, y] = [left, cy - noteH / 2];
	} else {
		// No room anywhere (a huge target): over it, at the bottom.
		side = 'below';
		[x, y] = [cx - w / 2, vh - MARGIN - noteH];
	}
	x = clamp(x, MARGIN, vw - MARGIN - w);
	y = clamp(y, MARGIN, vh - MARGIN - noteH);
	const note = { x, y, w, side };

	let arrow: Cutout['arrow'];
	if (side === 'below' || side === 'above') {
		const ax = clamp(cx, x + INSET, x + w - INSET);
		arrow =
			side === 'below'
				? { from: { x: ax, y }, to: { x: cx, y: hole.y + hole.h } }
				: { from: { x: ax, y: y + noteH }, to: { x: cx, y: hole.y } };
	} else {
		const ay = clamp(cy, y + INSET, y + noteH - INSET);
		arrow =
			side === 'right'
				? { from: { x, y: ay }, to: { x: hole.x + hole.w, y: cy } }
				: { from: { x: x + w, y: ay }, to: { x: hole.x, y: cy } };
	}
	return { hole, note, arrow };
}
