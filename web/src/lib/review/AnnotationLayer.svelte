<!--
	The annotation layer (D11): placing a point or a rectangle on the picture, over its content
	box (the letterbox and the still viewer's zoom and pan are taken out by `anchors.ts`).

	- Pointer: the viewer under it reads the gestures (`media/gestures.ts`) and calls `tap`, `rect`
	  and `cancel` here, in the overlay's own pixels; the letterbox takes no mark. This layer only draws.
	- Keyboard: Enter on the focused layer starts a crosshair at the centre; the arrows move it
	  by 1 % (Shift 10 %); R switches to sizing a rectangle (the arrows then change its size, R
	  again moves it); Enter places; Escape cancels.
	- A polite live region announces what was placed ("Point placed at 42 % across, 30 % down,
	  frame 121"). The watermark stays on top: this layer sits under it.
-->
<script lang="ts">
	import {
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
	let drag = $state<NormRect | null>(null);
	/** The keyboard crosshair (a point, or a rectangle while sizing). */
	let cross = $state<Norm | NormRect | null>(null);
	let sizing = $state(false);
	let said = $state('');

	const on = $derived(mode !== 'off');

	function describe(m: PlacedMark): string {
		if (m.kind === 'point') return `Point placed at ${percent(m.x)} % across, ${percent(m.y)} % down${where}`;
		return `Rectangle placed from ${percent(m.x)} % across, ${percent(m.y)} % down, ${percent(m.w)} % wide and ${percent(m.h)} % high${where}`;
	}

	function place(m: PlacedMark) {
		said = describe(m);
		cross = null;
		sizing = false;
		drag = null;
		onplace(m, at(m));
	}

	/** Where a mark is on screen now (viewport pixels). */
	export function at(m: { x: number; y: number }): { x: number; y: number } {
		const r = layer?.getBoundingClientRect();
		return { x: (r?.left ?? 0) + box.left + m.x * box.width, y: (r?.top ?? 0) + box.top + m.y * box.height };
	}

	/** A click or a tap on the picture. */
	export function tap(p: { x: number; y: number }) {
		const n = on ? toNorm(p.x, p.y, box) : null;
		if (n) place({ kind: 'point', x: n.x, y: n.y });
	}

	/** A drag on the picture: the rectangle as it grows, then placed. */
	export function rect(from: { x: number; y: number }, to: { x: number; y: number }, done: boolean) {
		const n = on ? toNorm(from.x, from.y, box) : null;
		if (!n) return;
		const r = rectFromDrag(n, toNormClamped(to.x, to.y, box));
		if (done) place({ kind: 'rect', ...r });
		else drag = r;
	}

	export function cancel() {
		drag = null;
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
	aria-label="Comment on the picture. Enter starts a crosshair, arrows move it, R makes a rectangle, Enter places, Escape cancels."
	data-testid="annotation-layer"
	data-mode={mode}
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
