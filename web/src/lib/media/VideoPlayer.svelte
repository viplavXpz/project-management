<!--
	The frame-accurate video player (D24): native <video> on the CFR proxies, the shown frame from
	`requestVideoFrameCallback` (`round(mediaTime × fps)`; a `timeupdate` fallback), seeks to frame
	centres. Never autoplays. Keyboard while it has focus: Space or K, ← →, Shift+← →, Home, End.
	When a URL expires (a media error), it asks for a fresh manifest and puts the same frame back.
-->
<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { clampFrame, frameFromMediaTime, roundedFps, seekTime, type Fps } from './frames';
	import {
		frameLabel,
		frameValueText,
		pickQuality,
		playerKey,
		qualityLabel,
		VIDEO_SHORTCUTS
	} from './player';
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
		label = 'Video'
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
			if (seekingTo === null) frame = clampFrame(frameFromMediaTime(meta.mediaTime, fps), frameCount);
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
		if (target.closest('select, input, textarea, summary')) return;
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

	function chooseQuality(e: Event) {
		const next = (e.currentTarget as HTMLSelectElement).value;
		const source = sources.find((s) => s.rendition === next);
		if (!source || next === rendition) return;
		rendition = next;
		status = `Quality ${qualityLabel(next)}`;
		load(source.url);
	}
</script>

<!-- The player takes its shortcuts while it (or a control in it) has focus, as players do. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
	class="player"
	role="group"
	aria-label={label}
	tabindex="0"
	data-testid="video-player"
	data-frame={frame}
	class:shaped={!!aspect && !fullscreen}
	style:--video-aspect={aspect}
	{onkeydown}
>
	<div class="screen">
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
			onseeked={() => (seekingTo = null)}
			{onloadedmetadata}
			{ontimeupdate}
			{onerror}
			onclick={toggle}
		></video>
		{#if failed}
			<p class="failed" role="alert">{failed}</p>
		{/if}
	</div>

	<div class="controls">
		<Scrubber {frame} {frameCount} {fps} {sprite} onseek={(f) => {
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
				{#if options.length > 1}
					<label class="quality">
						<span>Quality</span>
						<select class="field" value={rendition} onchange={chooseQuality}>
							{#each options as o (o.rendition)}
								<option value={o.rendition}>{qualityLabel(o.rendition)}</option>
							{/each}
						</select>
					</label>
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
		<details class="keys">
			<summary>Keyboard shortcuts</summary>
			<dl>
				{#each VIDEO_SHORTCUTS as [keys, what] (keys)}
					<div><dt>{keys}</dt><dd>{what}</dd></div>
				{/each}
			</dl>
		</details>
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
		background: #000;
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
	.ctl.primary {
		background: var(--accent);
		border-color: var(--accent);
		color: var(--on-accent);
	}
	.ctl svg {
		width: 22px;
		height: 22px;
		fill: currentColor;
	}
	.frame {
		font-variant-numeric: tabular-nums;
		color: var(--text-strong);
		font-size: 0.9rem;
	}
	.quality {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		color: var(--text-2);
		font-size: 0.85rem;
	}
	.quality .field {
		width: auto;
		min-height: 44px;
		padding: 0 var(--space-3);
	}
	.keys {
		margin-top: var(--space-2);
		color: var(--text-2);
		font-size: 0.85rem;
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
		.frame {
			order: -1;
			width: 100%;
		}
	}
</style>
