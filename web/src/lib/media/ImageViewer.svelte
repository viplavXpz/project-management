<!--
	The still viewer: fit (small images scale up to the stage), actual size, zoom with the wheel, pinch, the + − 0 keys and buttons, pan by
	dragging or with the arrow keys. Shows `image_review`, and loads `image_full` once zoomed above
	fit. A checkerboard shows behind images with alpha. On an expired URL it asks for a fresh
	manifest (the new URLs arrive as props).
	Plan 4: `view` (the zoom and pan) is bindable, and `overlay` draws over the image's content box
	as it is zoomed and panned, so a mark stays on the same spot of the picture at any zoom.
	Redesign W1: pointers go through `gestures.ts`. With `marking` a click or tap marks and a drag draws
	(Space or Alt and a drag pans); without it a drag pans, as before. `room` is the review room's
	quiet look; `kept` carries the zoom over to the same picture of another version (Before).
-->
<script lang="ts">
	import { untrack, type Snippet } from 'svelte';
	import { applyView, type ContentBox } from '$lib/review/anchors';
	import { clampPan, fitScale, imageKey, minZoom, needsFullRendition, zoomAround, type View } from './player';
	import { attachGestures, type Marking } from './gestures';
	import type { MediaSource } from './types';

	let {
		sources,
		width = null,
		height = null,
		hasAlpha = false,
		refresh,
		fullscreen = false,
		ontogglefullscreen,
		label = 'Image',
		view = $bindable({ x: 0, y: 0, scale: 1 }),
		overlay,
		marking,
		room = false,
		kept
	}: {
		sources: MediaSource[];
		/** The original's size (the rendition is drawn at this size, so swaps keep the layout). */
		width?: number | null;
		height?: number | null;
		hasAlpha?: boolean | null;
		refresh?: () => Promise<unknown>;
		fullscreen?: boolean;
		ontogglefullscreen?: () => void;
		label?: string;
		/** The zoom and pan (bindable). */
		view?: View;
		/** Drawn over the image, sized to its zoomed and panned content box. */
		overlay?: Snippet<[ContentBox]>;
		marking?: Marking;
		room?: boolean;
		/** The zoom and the picture's point in the middle of the box, kept by the page. */
		kept?: { zoom: number; cx: number; cy: number };
	} = $props();

	const review = $derived(
		sources.find((s) => s.rendition === 'image_review') ?? sources.find((s) => s.rendition === 'image_thumb')
	);
	const full = $derived(sources.find((s) => s.rendition === 'image_full'));
	const imgW = $derived(width ?? full?.width ?? review?.width ?? 1);
	const imgH = $derived(height ?? full?.height ?? review?.height ?? 1);

	let boxW = $state(0);
	let boxH = $state(0);
	let box: HTMLDivElement | undefined = $state();
	/** Zoom relative to fit (1 = fit). */
	let zoom = $state(1);
	let wantFull = $state(false);
	let fullReady = $state<string | null>(null);
	let status = $state('');
	let lastRefresh = -Infinity;

	const fit = $derived(fitScale(boxW, boxH, imgW, imgH));
	const maxZoom = $derived(Math.max(8, 4 / fit));
	const lowest = $derived(minZoom(fit));
	const src = $derived(full && fullReady === full.url ? full.url : review?.url);
	const rendition = $derived(full && fullReady === full.url ? 'image_full' : (review?.rendition ?? ''));
	const percent = $derived(Math.round(view.scale * 100));
	const contentBox = $derived(applyView({ left: 0, top: 0, width: imgW, height: imgH }, view));
	// QA3-11: one button is pressed at a time. At fit, Fit is; Actual size only when it differs.
	const atFit = $derived(zoom === 1);
	const atActual = $derived(!atFit && Math.abs(view.scale - 1) < 1e-6);

	// Fit (and re-fit on resize) while not zoomed in.
	$effect(() => {
		if (zoom === 1 && boxW > 0 && boxH > 0) {
			const p = clampPan(0, 0, fit, boxW, boxH, imgW, imgH);
			view = { ...p, scale: fit };
		}
	});

	// Once zoomed above fit, fetch `image_full` and show it when it has loaded.
	$effect(() => {
		if (needsFullRendition(zoom)) wantFull = true;
	});
	$effect(() => {
		const url = full?.url;
		if (!wantFull || !url || fullReady === url) return;
		const pre = new Image();
		pre.crossOrigin = 'anonymous';
		pre.onload = () => (fullReady = url);
		pre.src = url;
		return () => {
			pre.onload = null;
		};
	});

	// The same spot at the same zoom, when the page switches to this picture's other version.
	let restored = false;
	$effect(() => {
		if (restored || !(boxW > 0 && boxH > 0)) return;
		restored = true;
		if (!kept || kept.zoom <= 1) return;
		const { zoom: z, cx, cy } = kept;
		untrack(() => {
			const scale = fit * Math.min(maxZoom, z);
			zoom = Math.min(maxZoom, z);
			view = { ...clampPan(boxW / 2 - cx * imgW * scale, boxH / 2 - cy * imgH * scale, scale, boxW, boxH, imgW, imgH), scale };
		});
	});
	$effect(() => {
		if (!kept || !(boxW > 0) || !restored) return;
		kept.zoom = zoom;
		kept.cx = (boxW / 2 - view.x) / (imgW * view.scale);
		kept.cy = (boxH / 2 - view.y) / (imgH * view.scale);
	});

	function setZoom(next: number, px = boxW / 2, py = boxH / 2) {
		const z = Math.min(maxZoom, Math.max(lowest, next));
		const v = zoomAround(view, fit * z, px, py);
		zoom = z;
		view = { ...clampPan(v.x, v.y, v.scale, boxW, boxH, imgW, imgH), scale: v.scale };
		status = `Zoom ${Math.round(v.scale * 100)}%`;
	}

	function pan(dx: number, dy: number) {
		view = { ...clampPan(view.x + dx, view.y + dy, view.scale, boxW, boxH, imgW, imgH), scale: view.scale };
	}

	function onkeydown(e: KeyboardEvent) {
		if ((e.target as HTMLElement).closest('button, select, input')) return;
		const a = imageKey(e.key);
		if (!a) return;
		e.preventDefault();
		if (a.type === 'zoom') setZoom(zoom * a.factor);
		else if (a.type === 'fit') setZoom(1);
		else pan(a.dx * boxW * 0.1, a.dy * boxH * 0.1);
	}

	// Space (or Alt) and a drag pans while a plain drag draws.
	let space = $state(false);
	let alt = false;
	function onspace(e: KeyboardEvent, down: boolean) {
		alt = e.altKey;
		if (e.key !== ' ') return;
		const t = e.target as HTMLElement | null;
		if (down && t?.closest('button, a, input, textarea, select, summary, [role="dialog"], [role="menu"]')) return;
		if (down && marking) e.preventDefault();
		space = down;
	}

	let pinchZoom = 1;
	let touching = $state(false);
	$effect(() => {
		const el = box;
		if (!el) return;
		return attachGestures(
			el,
			{
				mode: () => marking?.mode ?? 'off',
				zoomed: () => zoom > 1,
				panning: () => space || alt,
				tap: (p) => marking?.tap(p),
				rect: (a, b, done) => marking?.rect(a, b, done),
				cancel: () => marking?.cancel(),
				pan,
				pinch: (f, at, start) => {
					if (start) pinchZoom = zoom;
					else setZoom(pinchZoom * f, at.x, at.y);
				},
				doubleTap: (p) => setZoom(zoom > 1 ? 1 : 2, p.x, p.y),
				touching: (on) => (touching = on)
			},
			(e, at) => setZoom(zoom * Math.exp(-e.deltaY * 0.002), at.x, at.y)
		);
	});

	async function onerror() {
		const t = performance.now();
		if (!refresh || t - lastRefresh < 5_000) {
			status = 'The image could not be loaded.';
			return;
		}
		lastRefresh = t;
		try {
			await refresh();
		} catch {
			status = 'The image could not be loaded.';
		}
	}
</script>

<svelte:window
	onkeydown={(e) => onspace(e, true)}
	onkeyup={(e) => onspace(e, false)}
	onblur={() => ((space = false), (alt = false))}
/>

<div class="viewer" class:room class:zoomed={zoom > 1} data-testid="image-viewer" data-zoom={zoom.toFixed(2)}>
	<!-- A focusable pan-and-zoom surface: it takes the + − 0 and arrow keys itself. -->
	<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
	<div
		class="box"
		class:zoomed={zoom > 1}
		role="application"
		aria-label={`${label}, zoom ${percent}%. Use plus and minus to zoom, 0 to fit, arrow keys to pan.`}
		tabindex="0"
		bind:this={box}
		bind:clientWidth={boxW}
		bind:clientHeight={boxH}
		class:marks={marking && marking.mode !== 'off' && !space}
		data-touching={touching ? '' : undefined}
		{onkeydown}
	>
		{#if src}
			<img
				{src}
				alt=""
				crossorigin="anonymous"
				draggable="false"
				class:alpha={hasAlpha}
				data-rendition={rendition}
				style:width={`${imgW}px`}
				style:height={`${imgH}px`}
				style:transform={`translate(${view.x}px, ${view.y}px) scale(${view.scale})`}
				{onerror}
			/>
		{/if}
		{#if overlay}
			<div class="overlay" data-testid="stage-overlay">{@render overlay(contentBox)}</div>
		{/if}
	</div>
	<div class="bar">
		<div class="group">
			<!-- F-8: aria-disabled, not disabled, so focus stays on the button at the limit. -->
			<button
				type="button"
				class="ctl"
				aria-label="Zoom out"
				aria-disabled={zoom <= lowest ? 'true' : undefined}
				onclick={() => zoom > lowest && setZoom(zoom * 0.8)}
			>
				<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 11h14v2H5z" /></svg>
			</button>
			<button type="button" class="btn quiet small" onclick={() => setZoom(1)} aria-pressed={atFit}>Fit</button>
			<!-- Round 4, ui 12: "Actual size" (one image pixel to one screen pixel), so the readout
			     beside it ("32%") is the only number on the bar. -->
			<button type="button" class="btn quiet small" onclick={() => setZoom(1 / fit)} aria-pressed={atActual}>
				Actual size
			</button>
			<button
				type="button"
				class="ctl"
				aria-label="Zoom in"
				aria-disabled={zoom >= maxZoom ? 'true' : undefined}
				onclick={() => zoom < maxZoom && setZoom(zoom * 1.25)}
			>
				<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M11 5h2v6h6v2h-6v6h-2v-6H5v-2h6z" /></svg>
			</button>
		</div>
		<span class="zoom" data-testid="zoom-display">{percent}%</span>
		{#if ontogglefullscreen}
			<button
				type="button"
				class="ctl"
				aria-label={fullscreen ? 'Exit fullscreen' : 'Fullscreen'}
				aria-pressed={fullscreen}
				onclick={ontogglefullscreen}
			>
				<svg viewBox="0 0 24 24" aria-hidden="true">
					<path d="M4 4h6v2H6v4H4zM14 4h6v6h-2V6h-4zM4 14h2v4h4v2H4zM18 14h2v6h-6v-2h4z" />
				</svg>
			</button>
		{/if}
	</div>
	<p class="sr-only" role="status" aria-live="polite">{status}</p>
</div>

<style>
	.viewer {
		display: flex;
		flex-direction: column;
		height: 100%;
		min-height: 0;
	}
	.box {
		position: relative;
		flex: 1;
		min-height: 0;
		overflow: hidden;
		background: var(--stage);
		cursor: grab;
		touch-action: none;
		user-select: none;
	}
	.box:active {
		cursor: grabbing;
	}
	.box.marks,
	.box.marks:active {
		cursor: crosshair;
	}
	/* The review room: one quiet row under the picture; on a phone only what floats over its corner. */
	.room .bar {
		justify-content: flex-start;
		padding: 0;
		background: var(--stage);
	}
	.room .bar > :last-child {
		margin-left: auto;
	}
	.room .ctl,
	.room .btn {
		border-color: transparent;
	}
	.room .btn[aria-pressed='true'] {
		border-color: var(--control-line);
	}
	.room .zoom {
		font: var(--t-label);
		color: var(--text-2);
	}
	@media (max-width: 767px), (max-height: 479px) {
		.room .bar {
			position: absolute;
			right: var(--space-2);
			bottom: var(--space-2);
			background: none;
		}
		.room .group > .ctl,
		.room .zoom,
		.room:not(.zoomed) .group {
			display: none;
		}
		.room .ctl,
		.room .btn {
			border-color: #fff;
			outline: 1px solid #000;
			background: rgb(20 20 20 / 0.82);
		}
	}
	img {
		position: absolute;
		left: 0;
		top: 0;
		max-width: none;
		transform-origin: 0 0;
		image-rendering: auto;
	}
	.overlay {
		position: absolute;
		inset: 0;
		pointer-events: none;
	}
	/* Alpha shows against a checkerboard, so transparent areas read as transparent. */
	img.alpha {
		background-color: #bbb;
		background-image: conic-gradient(#fff 25%, #bbb 0 50%, #fff 0 75%, #bbb 0);
		background-size: 16px 16px;
	}
	.bar {
		position: relative;
		z-index: 4;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2) var(--space-3);
		padding: var(--space-2) var(--space-3);
		background: var(--surface-1);
	}
	.group {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.btn.small {
		min-height: var(--hit-s);
		/* "Fit" is narrower than a touch target on its own. */
		min-width: var(--hit-s);
		padding: 0 var(--space-3);
	}
	/* On a phone the stage's controls are all 44 px (the touch --hit); the compact size is 36 there. */
	@media (pointer: coarse), (max-width: 767px) {
		.btn.small {
			min-height: var(--hit);
			min-width: var(--hit);
		}
	}
	.ctl {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: var(--hit-icon);
		height: var(--hit-icon);
		padding: 0;
		border-radius: 50%;
		border: 1px solid var(--text-2);
		background: transparent;
		color: var(--text-strong);
		cursor: pointer;
	}
	.ctl:disabled,
	.ctl[aria-disabled='true'] {
		opacity: 0.45;
		cursor: not-allowed;
	}
	.ctl svg {
		width: 22px;
		height: 22px;
		fill: currentColor;
	}
	.zoom {
		font-variant-numeric: tabular-nums;
		color: var(--text-strong);
	}
</style>
