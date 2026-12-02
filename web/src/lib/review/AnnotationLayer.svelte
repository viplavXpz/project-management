<!--
	The annotation layer (D11): placing a point or a rectangle on the picture, over its content
	box (the letterbox and the still viewer's zoom and pan are taken out by `anchors.ts`).

	- Pointer: a click places a point; a drag of more than 6 px draws a rectangle. On touch, a tap
	  places a point and a drag draws a rectangle; `touch-action: none` applies only while marking.
	- Keyboard: Enter on the focused layer starts a crosshair at the centre; the arrows move it
	  by 1 % (Shift 10 %); R switches to sizing a rectangle (the arrows then change its size, R
	  again moves it); Enter places; Escape cancels.
	- A polite live region announces what was placed ("Point placed at 42 % across, 30 % down,
	  frame 121"). The watermark stays on top: this layer sits under it.
-->
<script lang="ts">
	import {
		DRAG_THRESHOLD_PX,
		nudge,
		percent,
		rectFromDrag,
		toNorm,
		toNormClamped,
		type ContentBox,
		type Norm,
		type NormRect
	} from './anchors';

	export type PlacedMark = { kind: 'point'; x: number; y: number } | { kind: 'rect'; x: number; y: number; w: number; h: number };

	let {
		mode = 'off',
		box,
		where = '',
		onplace,
		oncancel
	}: {
		/** `point` and `rect` both accept clicks and drags; `rect` starts keyboard sizing as a rectangle. */
		mode?: 'off' | 'point' | 'rect';
		box: ContentBox;
		/** Appended to announcements, e.g. ", frame 121". */
		where?: string;
		/** The mark, and where it is on screen (viewport pixels, for a popover at the point). */
		onplace: (mark: PlacedMark, at: { x: number; y: number }) => void;
		oncancel?: () => void;
	} = $props();

	let layer: HTMLDivElement | undefined = $state();
	let start: { px: number; py: number; n: Norm } | null = null;
	let drag = $state<NormRect | null>(null);
	/** The keyboard crosshair (a point, or a rectangle while sizing). */
	let cross = $state<Norm | NormRect | null>(null);
	let sizing = $state(false);
	let said = $state('');

	const on = $derived(mode !== 'off');

	function local(e: PointerEvent): { px: number; py: number } {
		const r = layer!.getBoundingClientRect();
		return { px: e.clientX - r.left, py: e.clientY - r.top };
	}

	function describe(m: PlacedMark): string {
		if (m.kind === 'point') return `Point placed at ${percent(m.x)} % across, ${percent(m.y)} % down${where}`;
		return `Rectangle placed from ${percent(m.x)} % across, ${percent(m.y)} % down, ${percent(m.w)} % wide and ${percent(m.h)} % high${where}`;
	}

	function place(m: PlacedMark) {
		said = describe(m);
		cross = null;
		sizing = false;
		drag = null;
		const r = layer?.getBoundingClientRect();
		const ox = r?.left ?? 0;
		const oy = r?.top ?? 0;
		onplace(m, { x: ox + box.left + m.x * box.width, y: oy + box.top + m.y * box.height });
	}

	function onpointerdown(e: PointerEvent) {
		if (!on || e.button !== 0) return;
		e.stopPropagation();
		const { px, py } = local(e);
		const n = toNorm(px, py, box);
		if (!n) return; // the letterbox: not on the picture
		e.preventDefault();
		layer!.setPointerCapture(e.pointerId);
		start = { px, py, n };
	}

	function onpointermove(e: PointerEvent) {
		if (!start) return;
		e.stopPropagation();
		const { px, py } = local(e);
		if (Math.hypot(px - start.px, py - start.py) > DRAG_THRESHOLD_PX) {
			drag = rectFromDrag(start.n, toNormClamped(px, py, box));
		}
	}

	function onpointerup(e: PointerEvent) {
		if (!start) return;
		e.stopPropagation();
		if (layer?.hasPointerCapture(e.pointerId)) layer.releasePointerCapture(e.pointerId);
		const s = start;
		start = null;
		if (drag) {
			const r = drag;
			place({ kind: 'rect', ...r });
		} else {
			place({ kind: 'point', x: s.n.x, y: s.n.y });
		}
	}

	function onkeydown(e: KeyboardEvent) {
		if (!on) return;
		if (e.key === 'Enter') {
			e.preventDefault();
			e.stopPropagation();
			if (!cross) {
				cross = mode === 'rect' ? { x: 0.45, y: 0.45, w: 0.1, h: 0.1 } : { x: 0.5, y: 0.5 };
				sizing = false;
				said = mode === 'rect' ? 'Rectangle at the centre. Arrows move it, R changes its size, Enter places it.' : 'Crosshair at the centre. Arrows move it, R makes a rectangle, Enter places it.';
				return;
			}
			const c = cross;
			place('w' in c ? { kind: 'rect', ...c } : { kind: 'point', x: c.x, y: c.y });
			return;
		}
		if (!cross) return;
		if (e.key === 'Escape') {
			e.preventDefault();
			e.stopPropagation();
			cross = null;
			sizing = false;
			said = 'Marking cancelled.';
			oncancel?.();
			return;
		}
		if (e.key === 'r' || e.key === 'R') {
			e.preventDefault();
			e.stopPropagation();
			if ('w' in cross) {
				sizing = !sizing;
				said = sizing ? 'Sizing the rectangle: arrows change its size.' : 'Moving the rectangle: arrows move it.';
			} else {
				const p = cross;
				cross = { x: Math.max(0, Math.min(0.9, p.x - 0.05)), y: Math.max(0, Math.min(0.9, p.y - 0.05)), w: 0.1, h: 0.1 };
				sizing = true;
				said = 'Rectangle: arrows change its size, R moves it.';
			}
			return;
		}
		if (e.key.startsWith('Arrow')) {
			e.preventDefault();
			e.stopPropagation();
			cross = nudge(cross, e.key, e.shiftKey, sizing);
		}
	}

	// Leaving mark mode drops a half-drawn mark.
	$effect(() => {
		if (!on) {
			cross = null;
			drag = null;
			start = null;
			sizing = false;
		}
	});

	const shown = $derived(drag ?? cross);
	const isRect = (m: Norm | NormRect): m is NormRect => 'w' in m;
	const px = (v: number, axis: 'x' | 'y') => (axis === 'x' ? box.left + v * box.width : box.top + v * box.height);
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
	class="annotate"
	class:on
	bind:this={layer}
	role="application"
	tabindex={on ? 0 : -1}
	aria-hidden={on ? undefined : 'true'}
	aria-label="Mark the picture. Click to place a point, drag for a rectangle. With the keyboard: Enter starts a crosshair, arrows move it, R makes a rectangle, Enter places, Escape cancels."
	data-testid="annotation-layer"
	data-mode={mode}
	{onpointerdown}
	{onpointermove}
	{onpointerup}
	onpointercancel={() => {
		start = null;
		drag = null;
	}}
	{onkeydown}
>
	{#if shown}
		{#if isRect(shown)}
			<div
				class="rect"
				class:sizing
				data-testid="pending-rect"
				style:left={`${px(shown.x, 'x')}px`}
				style:top={`${px(shown.y, 'y')}px`}
				style:width={`${shown.w * box.width}px`}
				style:height={`${shown.h * box.height}px`}
			></div>
		{:else}
			<div class="cross" data-testid="crosshair" style:left={`${px(shown.x, 'x')}px`} style:top={`${px(shown.y, 'y')}px`}></div>
		{/if}
	{/if}
</div>
<p class="sr-only" role="status" aria-live="polite" data-testid="annotation-status">{said}</p>

<style>
	.annotate {
		position: absolute;
		inset: 0;
		pointer-events: none;
		z-index: 1;
	}
	.annotate.on {
		pointer-events: auto;
		cursor: crosshair;
		/* Only while marking: a drag draws instead of scrolling the page. */
		touch-action: none;
	}
	.annotate.on:focus-visible {
		outline: 3px solid var(--focus);
		outline-offset: -3px;
	}
	.rect {
		position: absolute;
		border: 2px dashed #fff;
		outline: 2px solid #000;
		background: color-mix(in srgb, var(--text-strong) 18%, transparent);
	}
	.rect.sizing {
		border-style: solid;
	}
	.cross {
		position: absolute;
		width: 28px;
		height: 28px;
		margin: -14px 0 0 -14px;
		border-radius: 50%;
		border: 2px solid #fff;
		outline: 2px solid #000;
	}
	.cross::before,
	.cross::after {
		content: '';
		position: absolute;
		background: #fff;
	}
	.cross::before {
		left: 12px;
		top: -8px;
		width: 2px;
		height: 40px;
	}
	.cross::after {
		top: 12px;
		left: -8px;
		height: 2px;
		width: 40px;
	}
</style>
