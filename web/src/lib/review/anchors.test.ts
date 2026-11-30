import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import {
	applyView,
	clampRect,
	containBox,
	fromNorm,
	nudge,
	rectFromDrag,
	toNorm,
	validateAnchor,
	type AnchorLike,
	type FileFacts,
	type PinLike
} from './anchors';

// The cases the server's `domain::review::validate_anchor` is tested with.
const fixture = JSON.parse(
	readFileSync(
		fileURLToPath(new URL('../../../../crates/domain/tests/fixtures/anchor_cases.json', import.meta.url)),
		'utf8'
	)
) as {
	files: Record<string, { kind: FileFacts['kind']; frame_count: number | null; glb_web: string[] }>;
	pin: Record<string, unknown> & { rendition: string };
	cases: { name: string; file: string; anchor: Record<string, unknown>; expect: string }[];
};

/** JSON has no NaN or infinities: the fixture writes them as strings. */
function revive(v: unknown): unknown {
	if (v === 'NaN') return NaN;
	if (v === 'Infinity') return Infinity;
	if (v === '-Infinity') return -Infinity;
	if (Array.isArray(v)) return v.map(revive);
	if (v && typeof v === 'object') return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, revive(x)]));
	return v;
}

/** A fixture pin: the base pin with the case's overrides; `M512` is a 512-character path. */
function pinOf(over: Record<string, unknown>): PinLike {
	const merged = { ...fixture.pin, ...(revive(over) as Record<string, unknown>) } as Record<string, unknown>;
	const path = merged.mesh_path as string;
	const m = /^M(\d+)$/.exec(path);
	return {
		...merged,
		mesh_path: m ? 'm'.repeat(Number(m[1])) : path,
		rendition_id: `id-${merged.rendition as string}`
	} as PinLike;
}

describe('anchor_validation_table', () => {
	for (const c of fixture.cases) {
		it(c.name, () => {
			const f = fixture.files[c.file];
			const facts: FileFacts = { kind: f.kind, frame_count: f.frame_count, glb_web: f.glb_web.map((n) => `id-${n}`) };
			const raw = revive(c.anchor) as Record<string, unknown>;
			const anchor = { ...raw, pin: 'pin' in raw ? pinOf(raw.pin as Record<string, unknown>) : undefined } as AnchorLike;
			expect(validateAnchor(facts, anchor)).toBe(c.expect);
		});
	}
});

describe('letterbox_and_zoom_round_trip', () => {
	it('letterboxes a 2.39:1 video in a 16:9 stage', () => {
		const box = containBox(1600, 900, 2390, 1000);
		expect(box.left).toBe(0);
		expect(box.width).toBe(1600);
		expect(box.height).toBeCloseTo(1600 / 2.39, 6);
		expect(box.top).toBeCloseTo((900 - 1600 / 2.39) / 2, 6);
		// The bars are outside the picture.
		expect(toNorm(800, 5, box)).toBeNull();
		const n = toNorm(400, 450, box)!;
		expect(n.x).toBeCloseTo(0.25, 9);
		expect(n.y).toBeCloseTo(0.5, 9);
		const back = fromNorm(n, box);
		expect(back.x).toBeCloseTo(400, 9);
		expect(back.y).toBeCloseTo(450, 9);
	});

	it('pillarboxes a vertical video', () => {
		const box = containBox(1600, 900, 1080, 1920);
		expect(box.top).toBe(0);
		expect(box.height).toBe(900);
		expect(toNorm(box.left - 1, 450, box)).toBeNull();
		expect(toNorm(box.left + box.width / 2, 450, box)).toEqual({ x: 0.5, y: 0.5 });
	});

	it('gives the same point at fit and zoomed in on a still', () => {
		const image = { left: 0, top: 0, width: 4000, height: 3000 };
		const fit = { x: 20, y: 0, scale: 0.25 };
		const zoomed = { x: -900, y: -600, scale: 1 };
		for (const n of [
			{ x: 0.5, y: 0.5 },
			{ x: 0.1, y: 0.9 },
			{ x: 1, y: 0 }
		]) {
			for (const view of [fit, zoomed]) {
				const p = fromNorm(n, image, view);
				const back = toNorm(p.x, p.y, image, view)!;
				expect(back.x).toBeCloseTo(n.x, 9);
				expect(back.y).toBeCloseTo(n.y, 9);
			}
		}
		expect(applyView(image, zoomed)).toEqual({ left: -900, top: -600, width: 4000, height: 3000 });
	});
});

describe('rect_from_drag_normalises_direction', () => {
	it('is the same rectangle whichever corner the drag starts from', () => {
		const a = { x: 0.6, y: 0.7 };
		const b = { x: 0.2, y: 0.3 };
		const r = rectFromDrag(a, b);
		expect(r.x).toBeCloseTo(0.2);
		expect(r.y).toBeCloseTo(0.3);
		expect(r.w).toBeCloseTo(0.4);
		expect(r.h).toBeCloseTo(0.4);
		expect(rectFromDrag(b, a)).toEqual(r);
		expect(rectFromDrag({ x: 0.2, y: 0.7 }, { x: 0.6, y: 0.3 })).toEqual(r);
	});

	it('keeps a degenerate drag a minimal rectangle inside the frame', () => {
		const r = rectFromDrag({ x: 1, y: 1 }, { x: 1, y: 1 });
		expect(r.w).toBeGreaterThan(0);
		expect(r.x + r.w).toBeLessThanOrEqual(1);
		expect(r.y + r.h).toBeLessThanOrEqual(1);
	});
});

describe('keyboard_nudge_clamps', () => {
	it('moves a point by 1 % and 10 % and stops at the edge', () => {
		expect(nudge({ x: 0.5, y: 0.5 }, 'ArrowRight', false).x).toBeCloseTo(0.51);
		expect(nudge({ x: 0.5, y: 0.5 }, 'ArrowUp', true).y).toBeCloseTo(0.4);
		expect(nudge({ x: 0.995, y: 0.5 }, 'ArrowRight', true)).toEqual({ x: 1, y: 0.5 });
		expect(nudge({ x: 0, y: 0 }, 'ArrowLeft', false)).toEqual({ x: 0, y: 0 });
		expect(nudge({ x: 0.3, y: 0.3 }, 'Enter', false)).toEqual({ x: 0.3, y: 0.3 });
	});

	it('moves or sizes a rectangle without leaving the frame', () => {
		const r = { x: 0.85, y: 0.1, w: 0.1, h: 0.1 };
		const moved = nudge(r, 'ArrowRight', true);
		expect(moved.x + moved.w).toBeLessThanOrEqual(1 + 1e-12);
		const grown = nudge(r, 'ArrowDown', false, true);
		expect(grown.h).toBeCloseTo(0.11);
		const shrunk = nudge({ x: 0.1, y: 0.1, w: 0.01, h: 0.2 }, 'ArrowLeft', true, true);
		expect(shrunk.w).toBeGreaterThan(0);
		expect(clampRect({ x: -1, y: 2, w: 3, h: NaN })).toEqual({ x: 0, y: 0.99, w: 1, h: 0.01 });
	});
});
