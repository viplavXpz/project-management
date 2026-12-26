<!--
	The viewer watermark (D10): the server's lines (name, email or phone, "Company: Project"),
	"(previewing as …)" in a preview, and the viewing time, tiled diagonally across the stage at
	about 11 % opacity. It never takes clicks and is hidden from assistive technology (it is
	decoration of the picture, not content). It moves every 30 s so it cannot be cropped or
	painted out frame by frame; with reduced motion it jumps instead of gliding. The time is
	refreshed on every whole minute. It lives inside the stage, so it stays in fullscreen. It covers
	the picture as drawn (the image or the film inside its frame, zoomed or panned), clipped to the
	stage, not the stage's surround (round 5, ui S8); with no picture element (a 3D canvas), and in
	full screen, it covers the stage. D18 keeps it an overlay.
-->
<script lang="ts" module>
	export interface MediaBox {
		left: number;
		top: number;
		width: number;
		height: number;
	}

	/** The film or image drawn in the stage (a film first; not a hidden one, not one in the watermark). */
	export function pictureOf(stage: Element, wm: Element): HTMLImageElement | HTMLVideoElement | null {
		for (const sel of ['video', 'img']) {
			for (const m of stage.querySelectorAll<HTMLImageElement | HTMLVideoElement>(sel)) {
				if (!wm.contains(m) && m.getClientRects().length > 0) return m;
			}
		}
		return null;
	}

	/**
	 * Where the picture is drawn, inside the stage and relative to it: the element's box, narrowed to
	 * its content where it is fitted with `object-fit: contain` (a film's frame), and clipped to the
	 * stage. Null (the whole stage) without a picture, or before its size is known.
	 */
	export function mediaBox(stage: HTMLElement, media: Element | null): MediaBox | null {
		if (!(media instanceof HTMLImageElement || media instanceof HTMLVideoElement)) return null;
		const s = stage.getBoundingClientRect();
		const r = media.getBoundingClientRect();
		let { left, top, width, height } = r;
		const nw = media instanceof HTMLVideoElement ? media.videoWidth : media.naturalWidth;
		const nh = media instanceof HTMLVideoElement ? media.videoHeight : media.naturalHeight;
		const fit = getComputedStyle(media).objectFit;
		if (nw > 0 && nh > 0 && (fit === 'contain' || fit === 'scale-down')) {
			const k = Math.min(width / nw, height / nh, fit === 'scale-down' ? 1 : Infinity);
			const w = nw * k;
			const h = nh * k;
			left += (width - w) / 2;
			top += (height - h) / 2;
			width = w;
			height = h;
		}
		const x0 = Math.max(left, s.left);
		const y0 = Math.max(top, s.top);
		const x1 = Math.min(left + width, s.right);
		const y1 = Math.min(top + height, s.bottom);
		if (x1 - x0 < 8 || y1 - y0 < 8) return null;
		const at = (v: number) => Math.round(v * 10) / 10;
		return { left: at(x0 - s.left - stage.clientLeft), top: at(y0 - s.top - stage.clientTop), width: at(x1 - x0), height: at(y1 - y0) };
	}

	export function sameBox(a: MediaBox | null, b: MediaBox | null): boolean {
		if (!a || !b) return a === b;
		return a.left === b.left && a.top === b.top && a.width === b.width && a.height === b.height;
	}
</script>

<script lang="ts">
	import { msUntilNextMinute, watermarkGrid, watermarkLines, watermarkOffset, WATERMARK_MOVE_MS } from './player';
	import type { WatermarkView } from './types';

	let { watermark }: { watermark: WatermarkView } = $props();

	// Tiles sized to the stage and enough of them to cover it rotated (QA3-4), at any size up to
	// a 4K fullscreen (F-11): see `watermarkGrid`.
	let width = $state(0);
	let height = $state(0);
	const grid = $derived(watermarkGrid(width, height));
	let now = $state(new Date());
	let tick = $state(0);

	// The picture's box inside the stage, or null for the whole stage.
	let wm = $state<HTMLElement>();
	let box = $state<MediaBox | null>(null);
	$effect(() => {
		const el = wm;
		const parent = el?.parentElement;
		if (!el || !parent) return;
		const stage: HTMLElement = parent;
		let frame = 0;
		let media: Element | null = null;
		const look = new MutationObserver(() => fit());
		const watch = () => {
			const now = pictureOf(stage, el);
			if (now === media) return;
			media = now;
			look.disconnect();
			look.observe(stage, { childList: true, subtree: true });
			// The zoom and the pan are a style on the image; a new file is a new src.
			if (media) look.observe(media, { attributes: true, attributeFilter: ['style', 'src', 'class'] });
		};
		function fit() {
			cancelAnimationFrame(frame);
			frame = requestAnimationFrame(() => {
				watch();
				const next = mediaBox(stage, media);
				if (!sameBox(next, box)) box = next;
			});
		}
		const sizes = new ResizeObserver(fit);
		sizes.observe(stage);
		stage.addEventListener('load', fit, true);
		stage.addEventListener('loadedmetadata', fit, true);
		document.addEventListener('fullscreenchange', fit);
		fit();
		return () => {
			cancelAnimationFrame(frame);
			look.disconnect();
			sizes.disconnect();
			stage.removeEventListener('load', fit, true);
			stage.removeEventListener('loadedmetadata', fit, true);
			document.removeEventListener('fullscreenchange', fit);
		};
	});

	const lines = $derived(watermarkLines(watermark, now));
	const offset = $derived(watermarkOffset(tick));

	$effect(() => {
		if (!watermark.enabled) return;
		const move = setInterval(() => (tick += 1), WATERMARK_MOVE_MS);
		let minute: ReturnType<typeof setInterval> | undefined;
		const first = setTimeout(() => {
			now = new Date();
			minute = setInterval(() => (now = new Date()), 60_000);
		}, msUntilNextMinute(Date.now()));
		return () => {
			clearInterval(move);
			clearTimeout(first);
			if (minute) clearInterval(minute);
		};
	});
</script>

{#if watermark.enabled}
	<div
		class="wm"
		aria-hidden="true"
		data-testid="watermark"
		data-offset={`${offset.x},${offset.y}`}
		data-fit={box ? 'picture' : 'stage'}
		style:left={box ? `${box.left}px` : undefined}
		style:top={box ? `${box.top}px` : undefined}
		style:width={box ? `${box.width}px` : undefined}
		style:height={box ? `${box.height}px` : undefined}
		style:right={box ? 'auto' : undefined}
		style:bottom={box ? 'auto' : undefined}
		bind:this={wm}
		bind:clientWidth={width}
		bind:clientHeight={height}
	>
		<div
			class="tiles"
			data-tiles={grid.count}
			style:--ox={offset.x}
			style:--oy={offset.y}
			style:--tile-w="{grid.tileW}px"
			style:--tile-h="{grid.tileH}px"
			style:--cols={grid.cols}
			style:left="{grid.left}px"
			style:top="{grid.top}px"
			style:width="{grid.layerW}px"
			style:height="{grid.layerH}px"
			style:font-size="{grid.fontPx}px"
		>
			{#each { length: grid.count } as _, i (i)}
				<div class="tile">
					{#each lines as line, j (j)}
						<span>{line}</span>
					{/each}
				</div>
			{/each}
		</div>
	</div>
{/if}

<style>
	.wm {
		position: absolute;
		inset: 0;
		overflow: hidden;
		pointer-events: none;
		user-select: none;
		z-index: 3;
	}
	/* In full screen (the Fullscreen API's, or the iOS stand-in) it covers the whole screen, as it
	   always did (F-11): straight away, not a frame after the fit. */
	:global(:fullscreen) > .wm,
	:global(.pseudo) > .wm {
		inset: 0 !important;
		width: auto !important;
		height: auto !important;
	}
	.tiles {
		position: absolute;
		display: grid;
		grid-template-columns: repeat(var(--cols), var(--tile-w));
		grid-auto-rows: var(--tile-h);
		align-content: start;
		opacity: 0.11;
		transform: translate(calc(var(--ox) * var(--tile-w) / 100), calc(var(--oy) * var(--tile-h) / 100))
			rotate(-30deg);
		transform-origin: center;
	}
	@media (prefers-reduced-motion: no-preference) {
		.tiles {
			transition: transform 2s ease-in-out;
		}
	}
	.tile {
		display: flex;
		flex-direction: column;
		justify-content: center;
		padding: 0 var(--space-3);
		color: #fff;
		line-height: 1.3;
		font-weight: 500;
		text-shadow: 0 0 1px #000;
		white-space: nowrap;
		overflow: hidden;
	}
</style>
