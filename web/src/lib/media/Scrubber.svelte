<!--
	The video scrubber: an ARIA slider over the frames (`aria-valuetext` "Frame 120 of 2400, 5.0
	seconds"), with a sprite thumbnail while hovering or dragging. Keys: ← → one frame, Shift+← →
	or Page Up/Down one second, Home and End. The whole 44 px tall strip takes the pointer.
	Comments (Plan 4): `ticks` marks the frames that have comments (decorative: the comment list is
	the accessible path), `range` draws an in–out range, and I / O call `onrangekey`.
-->
<script lang="ts">
	import { roundedFps, timecode, type Fps } from './frames';
	import { frameAtPosition, frameValueText, spriteTile } from './player';
	import type { MediaSprite } from './types';

	let {
		frame,
		frameCount,
		fps,
		sprite = null,
		onseek,
		label = 'Position',
		ticks = [],
		range = null,
		onrangekey
	}: {
		frame: number;
		frameCount: number;
		fps: Fps;
		sprite?: MediaSprite | null;
		/** A new frame was chosen (by key, click or drag). */
		onseek: (frame: number) => void;
		label?: string;
		ticks?: number[];
		range?: [number, number] | null;
		onrangekey?: (which: 'in' | 'out') => void;
	} = $props();

	let track: HTMLDivElement | undefined = $state();
	let dragging = $state(false);
	/** The frame under the pointer while hovering or dragging, and where (px from the left). */
	let preview = $state<{ frame: number; x: number } | null>(null);

	const last = $derived(Math.max(0, frameCount - 1));
	const percent = $derived(last > 0 ? (frame / last) * 100 : 0);
	const tile = $derived(preview && sprite ? spriteTile(preview.frame, sprite) : null);

	function at(e: PointerEvent): { frame: number; x: number } {
		const r = track!.getBoundingClientRect();
		const x = Math.min(r.width, Math.max(0, e.clientX - r.left));
		return { frame: frameAtPosition(x, r.width, frameCount), x };
	}

	function seek(f: number) {
		onseek(Math.min(last, Math.max(0, f)));
	}

	const at01 = (f: number) => (last > 0 ? (Math.min(last, Math.max(0, f)) / last) * 100 : 0);

	function onkeydown(e: KeyboardEvent) {
		if (onrangekey && !e.ctrlKey && !e.metaKey && !e.altKey && /^[ioIO]$/.test(e.key)) {
			e.preventDefault();
			e.stopPropagation();
			onrangekey(e.key.toLowerCase() === 'i' ? 'in' : 'out');
			return;
		}
		const second = roundedFps(fps);
		let next: number | null = null;
		if (e.key === 'ArrowLeft' || e.key === 'ArrowDown') next = frame - (e.shiftKey ? second : 1);
		else if (e.key === 'ArrowRight' || e.key === 'ArrowUp') next = frame + (e.shiftKey ? second : 1);
		else if (e.key === 'PageDown') next = frame - second;
		else if (e.key === 'PageUp') next = frame + second;
		else if (e.key === 'Home') next = 0;
		else if (e.key === 'End') next = last;
		if (next === null) return;
		e.preventDefault();
		e.stopPropagation();
		seek(next);
	}

	function onpointerdown(e: PointerEvent) {
		if (e.button !== 0) return;
		dragging = true;
		track!.setPointerCapture(e.pointerId);
		preview = at(e);
		seek(preview.frame);
	}
	function onpointermove(e: PointerEvent) {
		preview = at(e);
		if (dragging) seek(preview.frame);
	}
	function onpointerup(e: PointerEvent) {
		dragging = false;
		if (track?.hasPointerCapture(e.pointerId)) track.releasePointerCapture(e.pointerId);
		if (e.pointerType !== 'mouse') preview = null;
	}
</script>

<div
	class="scrubber"
	role="slider"
	tabindex="0"
	aria-label={label}
	aria-valuemin={0}
	aria-valuemax={last}
	aria-valuenow={frame}
	aria-valuetext={frameValueText(frame, frameCount, fps)}
	aria-orientation="horizontal"
	bind:this={track}
	{onkeydown}
	{onpointerdown}
	{onpointermove}
	{onpointerup}
	onpointercancel={onpointerup}
	onpointerleave={() => {
		if (!dragging) preview = null;
	}}
>
	<div class="rail"><div class="fill" style:width={`${percent}%`}></div></div>
	{#if range}
		<div
			class="range"
			data-testid="scrubber-range"
			aria-hidden="true"
			style:left={`${at01(range[0])}%`}
			style:width={`${Math.max(0.5, at01(range[1]) - at01(range[0]))}%`}
		></div>
	{/if}
	{#each ticks as t, i (i)}
		<div class="tick" aria-hidden="true" data-testid="comment-tick" style:left={`${at01(t)}%`}></div>
	{/each}
	<div class="thumb" style:left={`${percent}%`}></div>
	{#if preview}
		<div class="preview" style:left={`${preview.x}px`} aria-hidden="true">
			{#if tile}
				<div
					class="tile"
					style:width={`${tile.width}px`}
					style:height={`${tile.height}px`}
					style:background-image={`url("${tile.url}")`}
					style:background-position={`-${tile.x}px -${tile.y}px`}
					style:background-size={`${tile.sheetWidth}px ${tile.sheetHeight}px`}
				></div>
			{/if}
			<span>{timecode(preview.frame, fps)}</span>
		</div>
	{/if}
</div>

<style>
	.scrubber {
		position: relative;
		height: 44px;
		cursor: pointer;
		touch-action: none;
		border-radius: 8px;
	}
	.rail {
		position: absolute;
		left: 0;
		right: 0;
		top: 50%;
		height: 6px;
		margin-top: -3px;
		border-radius: 3px;
		background: var(--surface-3);
		outline: 1px solid var(--text-2);
		overflow: hidden;
	}
	.fill {
		height: 100%;
		background: var(--text-strong);
	}
	.range {
		position: absolute;
		top: 50%;
		height: 12px;
		margin-top: -6px;
		border-radius: 3px;
		background: color-mix(in srgb, var(--text-strong) 45%, transparent);
		outline: 2px solid var(--focus);
		pointer-events: none;
	}
	.tick {
		position: absolute;
		top: 4px;
		width: 3px;
		height: 10px;
		margin-left: -1px;
		border-radius: 1px;
		background: var(--text-strong);
		pointer-events: none;
	}
	.thumb {
		position: absolute;
		top: 50%;
		width: 18px;
		height: 18px;
		margin: -9px 0 0 -9px;
		border-radius: 50%;
		background: var(--text-strong);
		border: 2px solid var(--text-strong);
	}
	.preview {
		position: absolute;
		bottom: 100%;
		transform: translateX(-50%);
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 2px;
		padding: 4px;
		background: var(--surface-1);
		border: 1px solid var(--border);
		border-radius: 8px;
		color: var(--text-strong);
		font-size: 12px;
		font-variant-numeric: tabular-nums;
		pointer-events: none;
		z-index: 5;
	}
	.tile {
		background-repeat: no-repeat;
	}
	/* Contrast themes drop background colours: the played part and the comment ticks would vanish
	   (round 7, 6.9). Drawn in the theme's text colour, as the Meter's fill. */
	@media (forced-colors: active) {
		.fill,
		.tick {
			forced-color-adjust: none;
			background: CanvasText;
		}
	}
</style>
