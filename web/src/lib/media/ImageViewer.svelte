<!--
	The still viewer: fit (small images scale up to the stage), actual size, zoom with the wheel, pinch, the + − 0 keys and buttons, pan by
	dragging or with the arrow keys. Shows `image_review`, and loads `image_full` once zoomed above
	fit. A checkerboard shows behind images with alpha. On an expired URL it asks for a fresh
	manifest (the new URLs arrive as props).
	Plan 4: `view` (the zoom and pan) is bindable, and `overlay` draws over the image's content box
	as it is zoomed and panned, so a mark stays on the same spot of the picture at any zoom.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { applyView, type ContentBox } from '$lib/review/anchors';
	import { clampPan, fitScale, imageKey, minZoom, needsFullRendition, zoomAround, type View } from './player';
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
		overlay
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

	function setZoom(next: number, px = boxW / 2, py = boxH / 2) {
		const z = Math.min(maxZoom, Math.max(lowest, next));
		const v = zoomAround(view, fit * z, px, py);
		zoom = z;
		view = { ...clampPan(v.x, v.y, v.scale, boxW, boxH, imgW, imgH), scale: v.scale };
		status = `Zoom ${Math.round(v.scale * 100)} %`;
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

	// Wheel zoom needs a non-passive listener to stop the page scrolling.
	$effect(() => {
		const el = box;
		if (!el) return;
		const onwheel = (e: WheelEvent) => {
			e.preventDefault();
			const r = el.getBoundingClientRect();
			setZoom(zoom * Math.exp(-e.deltaY * 0.002), e.clientX - r.left, e.clientY - r.top);
		};
		el.addEventListener('wheel', onwheel, { passive: false });
		return () => el.removeEventListener('wheel', onwheel);
	});

	// Drag to pan; two pointers pinch.
	const pointers = new Map<number, { x: number; y: number }>();
	let pinch: { distance: number; zoom: number } | null = null;
	const distance = () => {
		const [a, b] = [...pointers.values()];
		return Math.hypot(a.x - b.x, a.y - b.y);
	};
	function onpointerdown(e: PointerEvent) {
		box!.setPointerCapture(e.pointerId);
		pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
		if (pointers.size === 2) pinch = { distance: distance(), zoom };
	}
	function onpointermove(e: PointerEvent) {
		const prev = pointers.get(e.pointerId);
		if (!prev) return;
		pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
		if (pointers.size === 2 && pinch) {
			const [a, b] = [...pointers.values()];
			const r = box!.getBoundingClientRect();
			setZoom(pinch.zoom * (distance() / Math.max(1, pinch.distance)), (a.x + b.x) / 2 - r.left, (a.y + b.y) / 2 - r.top);
		} else if (pointers.size === 1) {
			pan(e.clientX - prev.x, e.clientY - prev.y);
		}
	}
	function onpointerup(e: PointerEvent) {
		pointers.delete(e.pointerId);
		if (pointers.size < 2) pinch = null;
	}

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

<div class="viewer" data-testid="image-viewer">
	<!-- A focusable pan-and-zoom surface: it takes the + − 0 and arrow keys itself. -->
	<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
	<div
		class="box"
		class:zoomed={zoom > 1}
		role="application"
		aria-label={`${label}, zoom ${percent} %. Use plus and minus to zoom, 0 to fit, arrow keys to pan.`}
		tabindex="0"
		bind:this={box}
		bind:clientWidth={boxW}
		bind:clientHeight={boxH}
		{onkeydown}
		{onpointerdown}
		{onpointermove}
		{onpointerup}
		onpointercancel={onpointerup}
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
			<button type="button" class="btn secondary small" onclick={() => setZoom(1)} aria-pressed={atFit}>Fit</button>
			<!-- Says what it does; the zoom readout beside the buttons is the only "N %" (QA3-11). -->
			<button type="button" class="btn secondary small" onclick={() => setZoom(1 / fit)} aria-pressed={atActual}>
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
		<span class="zoom" data-testid="zoom-display">{percent} %</span>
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
		min-height: 44px;
		/* "Fit" is narrower than a 44 px touch target on its own. */
		min-width: 44px;
		padding: 0 var(--space-3);
	}
	.ctl {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: 44px;
		height: 44px;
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
