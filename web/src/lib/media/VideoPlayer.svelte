<!--
	The frame-accurate video player (D24): native <video> on the CFR proxies, the shown frame from
	`requestVideoFrameCallback` (`round(mediaTime × fps)`; a `timeupdate` fallback), seeks to frame
	centres. Never autoplays. Keyboard while it has focus: Space or K, ← →, Shift+← →, Home, End.
	When a URL expires (a media error), it asks for a fresh manifest and puts the same frame back.

	Exact frames (Plan 4 D29): while paused, a canvas over the <video> shows frame N decoded with
	WebCodecs (`exact-frame.ts`), so a comment is placed on exactly the frame the readout names.
	It is hidden while playing, off below 768 px, and the native frame stays on any failure
	(`data-exact` tells which one shows). `overlay` draws over the picture's content box (the
	annotation and marker layers); `ticks` and `range` mark comments on the scrubber; I and O set
	a range's in and out (`onrangekey`) while composing.

	Redesign W1 (`marking`, `room`): a tap while playing pauses, a tap while paused marks; play has its
	own button. The wheel, two fingers or a double tap zoom the picture; the exact canvas and the marks
	are in the same transform, so they stay on the pixel.
-->
<script lang="ts">
	import { onMount, tick, type Snippet } from 'svelte';
	import { containBox, type ContentBox } from '$lib/review/anchors';
	import { createExactFrames, type ExactFrames } from './exact-frame';
	import { clampFrame, frameFromMediaTime, roundedFps, seekTime, type Fps } from './frames';
	import {
		frameLabel,
		frameValueText,
		pickQuality,
		playerKey,
		qualityLabel,
		VIDEO_SHORTCUTS
	} from './player';
	import { attachGestures, type Marking } from './gestures';
	import Select from '$lib/ui/Select.svelte';
	import Scrubber from './Scrubber.svelte';
	import type { MediaSource, MediaSprite } from './types';

	let {
		sources,
		fps,
		frameCount,
		poster = null,
		sprite = null,
		frame = $bindable(0),
		refresh,
		fullscreen = false,
		ontogglefullscreen,
		label = 'Video',
		exactFrames = true,
		exact = $bindable(false),
		overlay,
		ticks = [],
		range = null,
		onrangekey,
		marking,
		room = false
	}: {
		sources: MediaSource[];
		fps: Fps;
		frameCount: number;
		poster?: string | null;
		sprite?: MediaSprite | null;
		frame?: number;
		/** Fetch a fresh manifest (new signed URLs); the parent passes the new `sources` down. */
		refresh?: () => Promise<unknown>;
		fullscreen?: boolean;
		ontogglefullscreen?: () => void;
		label?: string;
		/** Decode paused frames exactly with WebCodecs (forced off below 768 px, D29). */
		exactFrames?: boolean;
		/** Whether the shown paused frame is the exactly decoded one (readout, bindable). */
		exact?: boolean;
		/** Drawn over the picture, sized to its content box (the letterbox excluded). */
		overlay?: Snippet<[ContentBox]>;
		/** Frames with comments, marked on the scrubber. */
		ticks?: number[];
		/** The in–out range being shown or edited. */
		range?: [number, number] | null;
		/** I (in) or O (out) pressed while the player or scrubber has focus. */
		onrangekey?: (which: 'in' | 'out') => void;
		marking?: Marking;
		room?: boolean;
	} = $props();

	let video: HTMLVideoElement | undefined = $state();
	let playing = $state(false);
	let status = $state('');
	let failed = $state('');
	/** The rendition chosen (initially by viewport, then by the Quality menu). */
	let rendition = $state<string | null>(null);
	/** The URL the element is playing. It changes only on a quality switch or after an error. */
	let srcUrl = $state<string | null>(null);
	let phone = $state(false);
	/** Put back after the element loads a new URL. */
	let restore: { frame: number; play: boolean } | null = null;
	/** A seek in flight: frame callbacks before it lands must not overwrite `frame`. */
	let seekingTo: number | null = null;
	let lastRefresh = -Infinity;
	let frameHandle: number | null = null;

	const options = $derived(
		pickQuality(sources, {
			viewportWidth: typeof window === 'undefined' ? 1280 : window.innerWidth,
			dpr: typeof window === 'undefined' ? 1 : window.devicePixelRatio || 1,
			phone
		}).options
	);
	const current = $derived(sources.find((s) => s.rendition === rendition) ?? null);
	/** The picture's size from the element, for a manifest that does not give the proxy's size. */
	let natural = $state<{ w: number; h: number } | null>(null);
	// QA3-15: on a phone the screen takes the video's own shape (up to a maximum height), so a
	// vertical video fills the width instead of playing as a thin strip in a fixed-height box.
	const aspect = $derived.by(() => {
		const sized = current?.width && current?.height ? current : sources.find((s) => s.width && s.height);
		const w = sized?.width ?? natural?.w;
		const h = sized?.height ?? natural?.h;
		return w && h ? `${w} / ${h}` : null;
	});
	const rate = $derived(roundedFps(fps));

	// The picture's content box inside the screen, for the overlay.
	let screenW = $state(0);
	let screenH = $state(0);
	const box = $derived.by(() => {
		const sized = current?.width && current?.height ? current : sources.find((s) => s.width && s.height);
		const w = natural?.w ?? sized?.width ?? 16;
		const h = natural?.h ?? sized?.height ?? 9;
		const b = containBox(screenW, screenH, w, h);
		const z = look.zoom;
		return { left: look.x + b.left * z, top: look.y + b.top * z, width: b.width * z, height: b.height * z };
	});

	// Zoom and pan of the picture (the screen is the window on it).
	let look = $state({ zoom: 1, x: 0, y: 0 });
	const actualZoom = $derived(box.width > 0 && natural ? (natural.w * look.zoom) / box.width : 1);
	const MAX_ZOOM = 8;
	const within = (v: number, size: number, z: number) => Math.min(0, Math.max(size - size * z, v));
	function setZoom(next: number, px = screenW / 2, py = screenH / 2) {
		const z = Math.min(Math.max(MAX_ZOOM, actualZoom), Math.max(1, next));
		const ix = (px - look.x) / look.zoom;
		const iy = (py - look.y) / look.zoom;
		look = { zoom: z, x: within(px - ix * z, screenW, z), y: within(py - iy * z, screenH, z) };
		status = `Zoom ${Math.round(z * 100)} %`;
	}
	function panBy(dx: number, dy: number) {
		look = { ...look, x: within(look.x + dx, screenW, look.zoom), y: within(look.y + dy, screenH, look.zoom) };
	}
	let screen: HTMLDivElement | undefined = $state();
	let alt = false;
	let pinchZoom = 1;
	let touching = $state(false);
	$effect(() => {
		const el = screen;
		if (!el || !room) return;
		return attachGestures(
			el,
			{
				// While it plays nothing is marked: the tap pauses.
				mode: () => (playing ? 'off' : (marking?.mode ?? 'off')),
				zoomed: () => look.zoom > 1,
				panning: () => alt,
				tap: (p) => {
					if (playing) pause();
					else if (marking && marking.mode !== 'off') marking.tap(p);
					else void play();
				},
				rect: (a, b, done) => marking?.rect(a, b, done),
				cancel: () => marking?.cancel(),
				pan: panBy,
				pinch: (f, at, start) => {
					if (start) pinchZoom = look.zoom;
					else setZoom(pinchZoom * f, at.x, at.y);
				},
				doubleTap: (p) => setZoom(look.zoom > 1 ? 1 : 2, p.x, p.y),
				touching: (on) => (touching = on)
			},
			(e, at) => setZoom(look.zoom * Math.exp(-e.deltaY * 0.002), at.x, at.y)
		);
	});

	// Exact paused frames (D29).
	let canvas: HTMLCanvasElement | undefined = $state();
	let exactSource: ExactFrames | null = null;
	let exactUrl: string | null = null;
	let exactWanted = 0;
	const useExact = $derived(exactFrames && !phone);
	$effect(() => {
		const url = srcUrl;
		if (!useExact || !url) return;
		if (exactSource) {
			exactSource.setUrl(url);
			exactUrl = url;
			return;
		}
		if (exactUrl !== null) return;
		exactUrl = url;
		let cancelled = false;
		void createExactFrames(url, fps, frameCount).then((x) => {
			if (cancelled) return x?.dispose();
			exactSource = x;
			if (x && !playing) void paintExact(frame);
		});
		return () => {
			cancelled = true;
		};
	});
	$effect(() => () => {
		exactSource?.dispose();
		exactSource = null;
	});

	async function paintExact(n: number) {
		if (!exactSource || !canvas || playing) return;
		const ticket = ++exactWanted;
		const ok = await exactSource.draw(n, canvas);
		if (ticket !== exactWanted || playing) return;
		exact = ok && n === frame;
	}
	// Repaint whenever the paused frame changes; hide while playing.
	$effect(() => {
		const n = frame;
		if (playing) {
			exactWanted++;
			exact = false;
			return;
		}
		if (seekingTo !== null) return;
		void paintExact(n);
	});

	onMount(() => {
		phone = matchMedia('(max-width: 767px)').matches;
		const pick = pickQuality(sources, {
			viewportWidth: window.innerWidth,
			dpr: window.devicePixelRatio || 1,
			phone
		});
		rendition = pick.initial?.rendition ?? null;
		srcUrl = pick.initial?.url ?? null;
		return () => {
			clearTimeout(announceTimer);
			if (frameHandle !== null && video && hasFrameCallback(video)) {
				video.cancelVideoFrameCallback(frameHandle);
			}
		};
	});

	/** requestVideoFrameCallback is missing in older Firefox; `timeupdate` stands in. */
	function hasFrameCallback(v: HTMLVideoElement): boolean {
		return typeof (v as Partial<HTMLVideoElement>).requestVideoFrameCallback === 'function';
	}

	function watchFrames() {
		if (!video || !hasFrameCallback(video)) return;
		if (frameHandle !== null) video.cancelVideoFrameCallback(frameHandle);
		const onFrame = (_now: number, meta: VideoFrameCallbackMetadata) => {
			if (seekingTo === null && !video!.seeking) frame = clampFrame(frameFromMediaTime(meta.mediaTime, fps), frameCount);
			frameHandle = video!.requestVideoFrameCallback(onFrame);
		};
		frameHandle = video.requestVideoFrameCallback(onFrame);
	}

	function ontimeupdate() {
		// Fallback for browsers without requestVideoFrameCallback: currentTime is inside a frame.
		if (!video || hasFrameCallback(video) || seekingTo !== null || video.paused) return;
		frame = clampFrame(Math.floor((video.currentTime * fps.num) / fps.den + 1e-3), frameCount);
	}

	function onloadedmetadata() {
		if (video && video.videoWidth > 0 && video.videoHeight > 0) {
			natural = { w: video.videoWidth, h: video.videoHeight };
		}
		watchFrames();
		failed = '';
		const r = restore;
		restore = null;
		if (r) {
			seekFrame(r.frame);
			if (r.play) void play();
		} else if (frame > 0) {
			seekFrame(frame);
		}
	}

	/** Load another URL, keeping the frame and whether it was playing. */
	function load(url: string) {
		restore = { frame: seekingTo ?? frame, play: playing };
		srcUrl = url;
	}

	async function onerror() {
		const before = current?.url;
		if (before && before !== srcUrl) {
			// A refreshed manifest already has a new URL for this quality.
			status = 'Reconnecting the video…';
			load(before);
			return;
		}
		const t = performance.now();
		if (!refresh || t - lastRefresh < 5_000) {
			failed = 'The video could not be loaded. Try again in a moment.';
			status = failed;
			return;
		}
		lastRefresh = t;
		status = 'The video link expired. Reconnecting…';
		try {
			await refresh();
			await tick();
		} catch {
			failed = 'The video could not be loaded. Try again in a moment.';
			status = failed;
			return;
		}
		const next = current?.url;
		if (next && next !== srcUrl) load(next);
		else {
			failed = 'The video could not be loaded. Try again in a moment.';
			status = failed;
		}
	}

	export async function play() {
		if (!video) return;
		try {
			await video.play();
		} catch {
			// Interrupted by a pause or a new source: nothing to report.
		}
	}

	export function pause() {
		video?.pause();
	}

	export function seekFrame(n: number) {
		const target = clampFrame(n, frameCount);
		frame = target;
		if (!video) return;
		seekingTo = target;
		let t = seekTime(target, fps);
		if (Number.isFinite(video.duration) && t >= video.duration) t = Math.max(0, video.duration - 1e-3);
		video.currentTime = t;
	}

	/** Pause and move `n` frames (negative: back). */
	export function step(n: number) {
		pause();
		seekFrame((seekingTo ?? frame) + n);
		announceFrame();
	}

	let announceTimer: ReturnType<typeof setTimeout> | undefined;
	function announceFrame() {
		clearTimeout(announceTimer);
		announceTimer = setTimeout(() => (status = frameValueText(frame, frameCount, fps)), 400);
	}

	function toggle() {
		if (playing) pause();
		else void play();
	}

	function onkeydown(e: KeyboardEvent) {
		const target = e.target as HTMLElement;
		if (target.closest('select, input, textarea, summary, [role="combobox"]')) return;
		if (onrangekey && !e.ctrlKey && !e.metaKey && !e.altKey && (e.key === 'i' || e.key === 'I' || e.key === 'o' || e.key === 'O')) {
			e.preventDefault();
			onrangekey(e.key.toLowerCase() === 'i' ? 'in' : 'out');
			return;
		}
		const action = playerKey(e);
		if (!action) return;
		// Space on a button presses that button.
		if (e.key === ' ' && target.closest('button')) return;
		e.preventDefault();
		switch (action.type) {
			case 'toggle':
				toggle();
				break;
			case 'step':
				step(action.frames);
				break;
			case 'seconds':
				step(action.seconds * rate);
				break;
			case 'home':
				pause();
				seekFrame(0);
				announceFrame();
				break;
			case 'end':
				pause();
				seekFrame(frameCount - 1);
				announceFrame();
				break;
		}
	}

	function chooseQuality(next: string) {
		const source = sources.find((s) => s.rendition === next);
		if (!source || next === rendition) return;
		rendition = next;
		status = `Quality ${qualityLabel(next)}`;
		load(source.url);
	}
</script>

<svelte:window onkeydown={(e) => (alt = e.altKey)} onkeyup={(e) => (alt = e.altKey)} onblur={() => (alt = false)} />

<!-- The player takes its shortcuts while it (or a control in it) has focus, as players do. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
	class="player"
	role="group"
	aria-label={label}
	tabindex="0"
	data-testid="video-player"
	data-frame={frame}
	data-exact={exact ? 'true' : 'false'}
	class:shaped={!!aspect && !fullscreen && !room}
	class:room
	data-zoom={look.zoom.toFixed(2)}
	style:--video-aspect={aspect}
	{onkeydown}
>
	<div
		class="screen"
		class:marks={room && !playing && marking && marking.mode !== 'off'}
		bind:this={screen}
		bind:clientWidth={screenW}
		bind:clientHeight={screenH}
		data-touching={touching ? '' : undefined}
	>
		<div class="picture" style:transform={look.zoom === 1 ? undefined : `translate(${look.x}px, ${look.y}px) scale(${look.zoom})`}>
		<!-- svelte-ignore a11y_media_has_caption (review proxies carry no caption tracks) -->
		<video
			bind:this={video}
			src={srcUrl ?? undefined}
			poster={poster ?? undefined}
			crossorigin="anonymous"
			playsinline
			preload="metadata"
			onplay={() => {
				playing = true;
				status = 'Playing';
			}}
			onpause={() => {
				playing = false;
				status = `Paused. ${frameValueText(frame, frameCount, fps)}`;
			}}
			onended={() => (playing = false)}
			onseeked={() => {
				// Late news of an earlier seek: a newer one is under way (fast arrow keys).
				if (video?.seeking) return;
				seekingTo = null;
				if (!playing) void paintExact(frame);
			}}
			{onloadedmetadata}
			{ontimeupdate}
			{onerror}
			onclick={room ? undefined : toggle}
		></video>
		<canvas
			bind:this={canvas}
			class="exact"
			class:shown={exact && !playing}
			aria-hidden="true"
			data-testid="exact-frame"
		></canvas>
		</div>
		{#if overlay}
			<div class="overlay" data-testid="stage-overlay">{@render overlay(box)}</div>
		{/if}
		{#if failed}
			<p class="failed" role="alert">{failed}</p>
		{/if}
	</div>

	<div class="controls">
		<Scrubber {frame} {frameCount} {fps} {sprite} {ticks} {range} {onrangekey} onseek={(f) => {
			pause();
			seekFrame(f);
		}} />
		<div class="bar">
			<div class="group">
				<button type="button" class="ctl" aria-label="Previous frame" onclick={() => step(-1)}>
					<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 5h2v14H6zM20 5v14L9 12z" /></svg>
				</button>
				<button type="button" class="ctl primary" aria-label={playing ? 'Pause' : 'Play'} onclick={toggle}>
					{#if playing}
						<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 5h4v14H6zM14 5h4v14h-4z" /></svg>
					{:else}
						<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M7 4v16l13-8z" /></svg>
					{/if}
				</button>
				<button type="button" class="ctl" aria-label="Next frame" onclick={() => step(1)}>
					<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M16 5h2v14h-2zM4 5v14l11-7z" /></svg>
				</button>
			</div>
			<!-- Not a live region: it changes on every frame while playing (the status below speaks). -->
			<span class="frame" data-testid="frame-display">{frameLabel(frame, frameCount, fps)}</span>
			<div class="group">
				{#if room}
					<button type="button" class="btn quiet fit" aria-pressed={look.zoom === 1} onclick={() => setZoom(1)}>Fit</button>
					<button
						type="button"
						class="btn quiet fit"
						aria-pressed={look.zoom !== 1 && Math.abs(look.zoom - actualZoom) < 0.01}
						onclick={() => setZoom(actualZoom)}>100%</button
					>
				{/if}
				{#if options.length > 1}
					<div class="quality">
						<span aria-hidden="true">Quality</span>
						{#if fullscreen}
							<!-- A list in the page's body is hidden while the stage is fullscreen: the browser's own list shows. -->
							<select class="input" aria-label="Quality" value={rendition} onchange={(e) => chooseQuality(e.currentTarget.value)}>
								{#each options as o (o.rendition)}
									<option value={o.rendition}>{qualityLabel(o.rendition)}</option>
								{/each}
							</select>
						{:else}
							<div class="quality-select">
								<Select
									label="Quality"
									value={rendition ?? ''}
									options={options.map((o) => ({ value: o.rendition, label: qualityLabel(o.rendition) }))}
									onValueChange={chooseQuality}
								/>
							</div>
						{/if}
					</div>
				{/if}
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
		</div>
		{#if !room}
		<details class="keys">
			<summary>Keyboard shortcuts</summary>
			<dl>
				{#each VIDEO_SHORTCUTS as [keys, what] (keys)}
					<div><dt>{keys}</dt><dd>{what}</dd></div>
				{/each}
			</dl>
		</details>
		{/if}
	</div>
	<p class="sr-only" role="status" aria-live="polite">{status}</p>
</div>

<style>
	.player {
		display: flex;
		flex-direction: column;
		height: 100%;
		min-height: 0;
		border-radius: var(--radius-card);
	}
	.screen {
		position: relative;
		flex: 1;
		min-height: 0;
		display: flex;
		align-items: center;
		justify-content: center;
		background: var(--stage);
	}
	/* Phones: the screen has the video's aspect ratio, capped so the controls stay in view. */
	@media (max-width: 767px) {
		.player.shaped {
			height: auto;
		}
		.player.shaped .screen {
			flex: none;
			aspect-ratio: var(--video-aspect);
			max-height: 75svh;
		}
	}
	video {
		display: block;
		max-width: 100%;
		max-height: 100%;
		width: 100%;
		height: 100%;
		object-fit: contain;
	}
	/* The exactly decoded paused frame, drawn exactly where the <video> draws (object-fit: contain). */
	.exact {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
		object-fit: contain;
		visibility: hidden;
		pointer-events: none;
		z-index: 1;
	}
	.exact.shown {
		visibility: visible;
	}
	.overlay {
		position: absolute;
		inset: 0;
		z-index: 2;
		pointer-events: none;
	}
	.picture {
		position: absolute;
		inset: 0;
		transform-origin: 0 0;
	}
	.failed {
		position: absolute;
		inset: auto var(--space-4) var(--space-4);
		margin: 0;
		padding: var(--space-3);
		background: var(--surface-1);
		border: 1px solid var(--danger);
		border-radius: var(--radius-input);
		color: var(--text-strong);
		z-index: 4;
	}
	.controls {
		position: relative;
		z-index: 4;
		padding: var(--space-2) var(--space-3) var(--space-3);
		background: var(--surface-1);
	}
	.bar {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2) var(--space-3);
	}
	.group {
		display: flex;
		align-items: center;
		gap: var(--space-2);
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
	.ctl:hover {
		background: var(--surface-3);
	}
	.ctl svg {
		width: 22px;
		height: 22px;
		fill: currentColor;
	}
	.frame {
		font-variant-numeric: tabular-nums;
		color: var(--text-strong);
		font-size: 13px;
	}
	.quality {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		color: var(--text-2);
		font-size: 13px;
	}
	.quality-select {
		width: 6.5rem;
	}
	.quality .input {
		width: auto;
		min-height: 44px;
		padding: 0 var(--space-3);
	}
	.keys {
		margin-top: var(--space-2);
		color: var(--text-2);
		font-size: 13px;
	}
	.keys summary {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
		cursor: pointer;
	}
	.keys dl {
		display: grid;
		gap: var(--space-1);
		margin: 0;
	}
	.keys dl div {
		display: flex;
		gap: var(--space-3);
	}
	.keys dt {
		min-width: 9rem;
		color: var(--text-strong);
		font-weight: 600;
	}
	.keys dd {
		margin: 0;
	}
	@media (max-width: 767px) {
		.player:not(.room) .frame {
			order: -1;
			width: 100%;
		}
	}
	.room .screen {
		overflow: hidden;
		touch-action: none;
		user-select: none;
	}
	.room .screen.marks {
		cursor: crosshair;
	}
	.room .controls {
		padding: 0;
		background: var(--stage);
	}
	.room .ctl,
	.room .fit {
		border-color: transparent;
	}
	.room .fit {
		padding: 0 var(--space-3);
	}
	.room .fit[aria-pressed='true'] {
		border-color: var(--control-line);
	}
	@media (max-width: 767px), (max-height: 479px) {
		.room .controls {
			padding: 0 var(--space-2);
		}
		.room .bar {
			flex-wrap: nowrap;
			gap: var(--space-1);
		}
		.room .group {
			gap: 0;
		}
		.room .quality,
		.room .fit[aria-pressed='true'],
		.room .fit:nth-child(2) {
			display: none;
		}
		.room .frame {
			font: var(--t-tiny);
			text-align: center;
		}
	}
</style>
