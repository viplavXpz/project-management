/**
 * Dragging bars (Plan 5 S2): pointer events feed the pure reducer in `drag.ts`. One controller
 * per page; a drag started on a bar or a tray item follows the pointer on `window` (so it works
 * over any row), auto-scrolls the timeline at its edges (at most one day width per frame),
 * cancels on Escape, and on drop asks `host.onchange` to make the change.
 *
 * Dragging moves one element by a transform; nothing else is redrawn while the pointer moves
 * (only the drag state and the highlighted row change).
 */
import type { BarModel } from './layout';
import {
	changeFromDrop,
	reduce,
	type ChangeParts,
	type DragState,
	type GrabMode,
	type Target
} from './drag';
import type { ViewMode } from './types';

export interface DragHost {
	dayWidth: () => number;
	view: () => ViewMode;
	/** The scrolling timeline, for auto-scroll and the scroll since the press. */
	scroller: () => HTMLElement | null | undefined;
	/** The finished drag's change; the bar stays where it was dropped until this settles. */
	onchange: (bar: BarModel, parts: ChangeParts) => Promise<void>;
}

/** The row, or the tray, under a point (not counting the bar being dragged). */
export function targetAt(x: number, y: number): Target {
	for (const el of document.elementsFromPoint(x, y)) {
		// The bar being dragged follows the pointer and sits on top: look through it, or the row it
		// started in would always win.
		if ((el as HTMLElement).closest?.('[data-dragging]')) continue;
		const row = (el as HTMLElement).closest?.('[data-row-id]') as HTMLElement | null;
		if (row?.dataset.rowId) return { kind: 'row', id: row.dataset.rowId };
		if ((el as HTMLElement).closest?.('[data-tray-drop]')) return { kind: 'tray' };
	}
	return null;
}

/** Whether the pointer is a fine one (a mouse): touch devices change dates in the dialog. */
export function finePointer(): boolean {
	return typeof matchMedia !== 'undefined' && matchMedia('(pointer: fine)').matches;
}

export class DragController {
	state = $state<DragState>({ phase: 'idle' });
	/** The bar being dragged (or saved after a drop). */
	bar = $state<BarModel | null>(null);
	/** The pointer's vertical travel, for the bar's transform. */
	dy = $state(0);
	/** True just after a real drag, so the click that follows it opens nothing. */
	suppressClick = false;

	#host: DragHost;
	#tray = false;
	#x = 0;
	#y = 0;
	#y0 = 0;
	#scroll0 = 0;
	#raf = 0;

	constructor(host: DragHost) {
		this.#host = host;
	}

	/** The drag in progress for this bar, if any. */
	for(key: string): Extract<DragState, { phase: 'dragging' | 'dropped' }> | null {
		if (this.bar?.key !== key) return null;
		return this.state.phase === 'dragging' || this.state.phase === 'dropped' ? this.state : null;
	}

	/** The row the pointer is over while dragging (for the highlight). */
	get target(): Target {
		return this.state.phase === 'dragging' ? this.state.target : null;
	}

	get active(): boolean {
		return this.state.phase === 'dragging';
	}

	press(e: PointerEvent, bar: BarModel, mode: GrabMode, origin: string | null, tray = false) {
		if (this.state.phase === 'pressed' || this.state.phase === 'dragging' || this.state.phase === 'dropped') return;
		if (e.pointerType === 'mouse' && e.button !== 0) return;
		this.bar = bar;
		this.#tray = tray;
		this.dy = 0;
		this.#x = e.clientX;
		this.#y = e.clientY;
		this.#y0 = e.clientY;
		this.#scroll0 = this.#host.scroller()?.scrollLeft ?? 0;
		this.state = reduce(
			{ phase: 'idle' },
			{ type: 'press', x: e.clientX, y: e.clientY, mode, start: bar.start, end: bar.end, origin }
		);
		window.addEventListener('pointermove', this.#move);
		window.addEventListener('pointerup', this.#up);
		window.addEventListener('pointercancel', this.#cancel);
		window.addEventListener('keydown', this.#key, true);
	}

	#feed() {
		const bar = this.bar;
		if (!bar) return;
		const scrolled = (this.#host.scroller()?.scrollLeft ?? 0) - this.#scroll0;
		const target =
			bar.canAssign && this.#host.view() === 'person' ? targetAt(this.#x, this.#y) : null;
		this.state = reduce(this.state, {
			type: 'move',
			x: this.#x + scrolled,
			y: this.#y,
			dayWidth: this.#tray ? Number.POSITIVE_INFINITY : this.#host.dayWidth(),
			target
		});
		this.dy = this.#y - this.#y0;
	}

	#move = (e: PointerEvent) => {
		this.#x = e.clientX;
		this.#y = e.clientY;
		this.#feed();
		if (this.state.phase === 'dragging' && !this.#raf) this.#raf = requestAnimationFrame(this.#scrollStep);
	};

	/** Scroll the timeline while the pointer rests at its left or right edge. */
	#scrollStep = () => {
		this.#raf = 0;
		const scroller = this.#host.scroller();
		if (this.state.phase !== 'dragging' || !scroller || this.#tray) return;
		const rect = scroller.getBoundingClientRect();
		const dw = this.#host.dayWidth();
		const edge = 48;
		let by = 0;
		if (this.#x > rect.right - edge) by = Math.min(dw, ((this.#x - (rect.right - edge)) / edge) * dw);
		else if (this.#x < rect.left + edge + 200) by = -Math.min(dw, ((rect.left + edge + 200 - this.#x) / edge) * dw);
		if (by !== 0) {
			scroller.scrollLeft += by;
			this.#feed();
		}
		this.#raf = requestAnimationFrame(this.#scrollStep);
	};

	#key = (e: KeyboardEvent) => {
		if (e.key !== 'Escape') return;
		e.preventDefault();
		e.stopPropagation();
		this.#cancel();
	};

	#cancel = () => {
		const wasDragging = this.state.phase === 'dragging';
		this.state = reduce(this.state, { type: 'escape' });
		if (wasDragging) this.#markDragged();
		this.#end();
		this.state = { phase: 'idle' };
		this.bar = null;
		this.dy = 0;
	};

	#markDragged() {
		this.suppressClick = true;
		setTimeout(() => (this.suppressClick = false), 0);
	}

	#up = () => {
		const bar = this.bar;
		const wasDragging = this.state.phase === 'dragging';
		this.state = reduce(this.state, { type: 'release' });
		this.#end();
		if (wasDragging) this.#markDragged();
		const parts = bar ? changeFromDrop(this.state, bar, this.#host.view()) : null;
		if (!bar || !parts) {
			this.state = { phase: 'idle' };
			this.bar = null;
			this.dy = 0;
			return;
		}
		// The bar stays where it was dropped, saving, until the change settles.
		void this.#host.onchange(bar, parts).finally(() => {
			this.state = { phase: 'idle' };
			this.bar = null;
			this.dy = 0;
		});
	};

	#end() {
		window.removeEventListener('pointermove', this.#move);
		window.removeEventListener('pointerup', this.#up);
		window.removeEventListener('pointercancel', this.#cancel);
		window.removeEventListener('keydown', this.#key, true);
		if (this.#raf) cancelAnimationFrame(this.#raf);
		this.#raf = 0;
	}
}
