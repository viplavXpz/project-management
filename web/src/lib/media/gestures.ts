/**
 * The review stage's pointer language, one for stills and video (redesign W1, critique M6):
 *
 * - **Mouse**: a click marks a point, a drag draws a rectangle, Space or the middle button and a
 *   drag pans, the wheel zooms.
 * - **Touch**: a tap marks a point, a double tap switches between Fit and 2x, two fingers zoom and
 *   pan, one finger pans while zoomed in (at Fit it is left to the page, which scrolls). With
 *   `area` on (the composer's "Make it an area") one finger draws a rectangle instead.
 * - Where nothing may be marked a drag pans and a click does nothing.
 *
 * `createGestures` is the state machine over plain events (unit-tested); `attachGestures` wires it
 * to an element. Positions are CSS pixels in that element.
 */

/** Movement beyond this (CSS pixels) is a drag. */
export const MOUSE_SLOP = 6;
export const TOUCH_SLOP = 10;
/** A second tap within this time is a double tap; a single one is acted on after it. */
export const DOUBLE_TAP_MS = 280;
/** A finger held longer than this is not a tap. */
export const TAP_MAX_MS = 600;

export interface Point {
	x: number;
	y: number;
}

export interface GestureHandlers {
	/** `off`: nothing can be marked. `area`: one finger draws too. */
	mode(): 'off' | 'point' | 'area';
	/** Zoomed in beyond Fit. */
	zoomed(): boolean;
	/** Space is held: the drag pans. */
	panning(): boolean;
	tap(p: Point): void;
	/** A rectangle being drawn (`done` once). */
	rect(from: Point, to: Point, done: boolean): void;
	/** A rectangle given up (a second finger came down). */
	cancel(): void;
	pan(dx: number, dy: number): void;
	/** `factor` since the fingers came down; `at` is between them. */
	pinch(factor: number, at: Point, start: boolean): void;
	doubleTap(p: Point): void;
	/** A finger went down or all went up: marks fade meanwhile. */
	touching(on: boolean): void;
}

export interface PointerInput {
	id: number;
	x: number;
	y: number;
	type: string;
	/** 0 main, 1 middle. */
	button: number;
	time: number;
	/** The press began on a mark: it is the mark's own click, but a second finger may still pinch. */
	onControl: boolean;
}

interface Held extends Point {
	start: Point;
	time: number;
	type: string;
	button: number;
	onControl: boolean;
	moved: boolean;
}

export function createGestures(h: GestureHandlers, later: (fn: () => void, ms: number) => () => void) {
	const held = new Map<number, Held>();
	let pinchFrom: { distance: number; mid: Point } | null = null;
	let drawing = false;
	/** After a pinch the fingers still down do nothing until all are up. */
	let spent = false;
	let waiting: { cancel: () => void; at: Point; time: number } | null = null;

	const two = () => {
		const [a, b] = [...held.values()];
		return { distance: Math.hypot(a.x - b.x, a.y - b.y), mid: { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 } };
	};
	const draws = (p: Held) =>
		!p.onControl && !h.panning() && p.button === 0 && (p.type === 'touch' ? h.mode() === 'area' : h.mode() !== 'off');

	return {
		down(e: PointerInput) {
			held.set(e.id, {
				x: e.x,
				y: e.y,
				start: { x: e.x, y: e.y },
				time: e.time,
				type: e.type,
				button: e.button,
				onControl: e.onControl,
				moved: false
			});
			if (e.type === 'touch') h.touching(true);
			if (held.size === 2) {
				if (drawing) h.cancel();
				drawing = false;
				waiting?.cancel();
				waiting = null;
				pinchFrom = two();
				spent = true;
				h.pinch(1, pinchFrom.mid, true);
			}
		},
		move(e: PointerInput) {
			const p = held.get(e.id);
			if (!p) return;
			const dx = e.x - p.x;
			const dy = e.y - p.y;
			p.x = e.x;
			p.y = e.y;
			if (held.size === 2 && pinchFrom) {
				const now = two();
				h.pan(now.mid.x - pinchFrom.mid.x, now.mid.y - pinchFrom.mid.y);
				h.pinch(now.distance / Math.max(1, pinchFrom.distance), now.mid, false);
				pinchFrom = { ...pinchFrom, mid: now.mid };
				return;
			}
			if (spent || held.size !== 1) return;
			if (!p.moved) {
				const slop = p.type === 'touch' ? TOUCH_SLOP : MOUSE_SLOP;
				if (Math.hypot(p.x - p.start.x, p.y - p.start.y) <= slop) return;
				p.moved = true;
				drawing = draws(p);
				if (!drawing) {
					if (!p.onControl) h.pan(p.x - p.start.x, p.y - p.start.y);
					return;
				}
			}
			if (drawing) h.rect(p.start, { x: p.x, y: p.y }, false);
			else if (!p.onControl) h.pan(dx, dy);
		},
		up(e: PointerInput) {
			const p = held.get(e.id);
			if (!p) return;
			held.delete(e.id);
			if (held.size < 2) pinchFrom = null;
			if (held.size === 0 && p.type === 'touch') h.touching(false);
			const was = spent;
			if (held.size === 0) spent = false;
			if (was || held.size > 0) return;
			if (drawing) {
				drawing = false;
				h.rect(p.start, { x: p.x, y: p.y }, true);
				return;
			}
			if (p.moved || p.onControl || p.button !== 0) return;
			const at = { ...p.start };
			if (p.type !== 'touch') {
				if (!h.panning()) h.tap(at);
				return;
			}
			if (e.time - p.time > TAP_MAX_MS) return;
			if (waiting && e.time - waiting.time <= DOUBLE_TAP_MS + 40 && Math.hypot(at.x - waiting.at.x, at.y - waiting.at.y) < 40) {
				waiting.cancel();
				waiting = null;
				h.doubleTap(at);
				return;
			}
			const cancel = later(() => {
				waiting = null;
				h.tap(at);
			}, DOUBLE_TAP_MS);
			waiting = { cancel, at, time: e.time };
		},
		/** The browser took the pointer (it scrolls the page): nothing was marked. */
		drop(id: number) {
			if (!held.delete(id)) return;
			if (drawing) h.cancel();
			drawing = false;
			pinchFrom = null;
			if (held.size === 0) {
				spent = false;
				h.touching(false);
			}
		},
		stop() {
			waiting?.cancel();
			waiting = null;
			held.clear();
		}
	};
}

/** Wire the gestures to the picture's element. Returns the function that takes them off again. */
export function attachGestures(el: HTMLElement, h: GestureHandlers, wheel?: (e: WheelEvent, at: Point) => void): () => void {
	const g = createGestures(h, (fn, ms) => {
		const t = setTimeout(fn, ms);
		return () => clearTimeout(t);
	});
	const input = (e: PointerEvent): PointerInput => {
		const r = el.getBoundingClientRect();
		const target = e.target as Element | null;
		return {
			id: e.pointerId,
			x: e.clientX - r.left,
			y: e.clientY - r.top,
			type: e.pointerType === 'pen' ? 'mouse' : e.pointerType,
			button: e.button,
			time: e.timeStamp,
			onControl: !!target?.closest('button, a, input, select, [data-stage-control]')
		};
	};
	const down = (e: PointerEvent) => {
		if (e.button > 1) return;
		const i = input(e);
		// A drag that leaves the picture stays ours; a mark keeps its own click.
		if (!i.onControl) el.setPointerCapture(e.pointerId);
		if (e.button === 1) e.preventDefault();
		g.down(i);
	};
	const move = (e: PointerEvent) => g.move(input(e));
	const up = (e: PointerEvent) => g.up(input(e));
	const drop = (e: PointerEvent) => g.drop(e.pointerId);
	const onwheel = (e: WheelEvent) => {
		const r = el.getBoundingClientRect();
		e.preventDefault();
		wheel?.(e, { x: e.clientX - r.left, y: e.clientY - r.top });
	};
	el.addEventListener('pointerdown', down);
	el.addEventListener('pointermove', move);
	el.addEventListener('pointerup', up);
	el.addEventListener('pointercancel', drop);
	if (wheel) el.addEventListener('wheel', onwheel, { passive: false });
	return () => {
		g.stop();
		el.removeEventListener('pointerdown', down);
		el.removeEventListener('pointermove', move);
		el.removeEventListener('pointerup', up);
		el.removeEventListener('pointercancel', drop);
		el.removeEventListener('wheel', onwheel);
	};
}

/** What the page wants from taps and drags on the picture. `box` is the picture as it is drawn. */
export interface Marking {
	mode: 'off' | 'point' | 'area';
	tap(p: Point): void;
	rect(from: Point, to: Point, done: boolean): void;
	cancel(): void;
}
