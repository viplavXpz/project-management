<!--
	The viewer watermark (D10): the server's lines (name, email or phone, "Company: Project"),
	"(previewing as …)" in a preview, and the viewing time, tiled diagonally across the stage at
	about 15 % opacity. It never takes clicks and is hidden from assistive technology (it is
	decoration of the picture, not content). It moves every 30 s so it cannot be cropped or
	painted out frame by frame; with reduced motion it jumps instead of gliding. The time is
	refreshed on every whole minute. It lives inside the stage, so it stays in fullscreen.
-->
<script lang="ts">
	import { msUntilNextMinute, watermarkLines, watermarkOffset, WATERMARK_MOVE_MS } from './player';
	import type { WatermarkView } from './types';

	let { watermark }: { watermark: WatermarkView } = $props();

	// Enough tiles to cover the rotated layer (220 % of the stage) at 272 × 136 px each.
	let width = $state(0);
	let height = $state(0);
	const tiles = $derived(
		Math.min(800, Math.max(12, Math.ceil((width * 2.2) / 272) * Math.ceil((height * 2.2) / 136)))
	);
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
		<div class="tiles" style:--ox={offset.x} style:--oy={offset.y}>
			{#each { length: tiles } as _, i (i)}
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
		--tile-w: 17rem;
		--tile-h: 8.5rem;
		position: absolute;
		left: -60%;
		top: -60%;
		width: 220%;
		height: 220%;
		display: grid;
		grid-template-columns: repeat(auto-fill, var(--tile-w));		grid-auto-rows: var(--tile-h);
		align-content: start;
		opacity: 0.15;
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
		font-size: 0.8rem;
		line-height: 1.3;
		font-weight: 600;
		text-shadow: 0 0 2px #000;
		white-space: nowrap;
		overflow: hidden;
	}
</style>
