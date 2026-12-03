<!--
	The viewer watermark (D10): the server's lines (name, email or phone, "Company: Project"),
	"(previewing as …)" in a preview, and the viewing time, tiled diagonally across the stage at
	about 11 % opacity. It never takes clicks and is hidden from assistive technology (it is
	decoration of the picture, not content). It moves every 30 s so it cannot be cropped or
	painted out frame by frame; with reduced motion it jumps instead of gliding. The time is
	refreshed on every whole minute. It lives inside the stage, so it stays in fullscreen.
-->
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
