<!--
	One file on stage: the right player for the manifest's media kind, with the viewer watermark
	on top (D10). The `stage` element is what goes fullscreen, so the watermark goes with it.
	Where the Fullscreen API cannot take an element (iOS Safari only fullscreens <video>, which
	would drop the overlay) the stage fills the viewport with CSS instead; Escape leaves it.
	Plan 4: `overlay` draws the annotation and marker layers over the media's content box (video
	and stills; under the watermark, which stays on top); `seek(frame)` pauses and shows a frame;
	`exactFrames`, `ticks`, `range` and `onrangekey` reach the video player. Models (Slice C):
	`pins`, `pinMode`, `onpin`, `onselectpin`, `selectedPin`, `studioTools` and `onsavelook` reach
	the 3D viewer, which also shows the studio look from the manifest.
-->
<script lang="ts">
	import { onMount, type Snippet } from 'svelte';
	import type { ContentBox } from '$lib/review/anchors';
	import { failureSentence } from '$lib/admin/errors';
	import { markDialogOpen } from '$lib/ui/dialog-flag';
	import type { Marking } from './gestures';
	import ImageViewer from './ImageViewer.svelte';
	import ModelViewer from './ModelViewer.svelte';
	import VideoPlayer from './VideoPlayer.svelte';
	import Watermark from './Watermark.svelte';
	import { isStudioManifest, type MediaManifest } from './types';
	import type { LookSetting, PinData, PinMarker } from '$lib/review/pins';

	let {
		manifest,
		refresh,
		label = 'Media',
		frame = $bindable(0),
		stage = $bindable(),
		exact = $bindable(false),
		exactFrames = true,
		overlay,
		ticks = [],
		range = null,
		onrangekey,
		pins = [],
		pinMode = false,
		onpin,
		onselectpin,
		selectedPin = null,
		studioTools = false,
		onsavelook,
		marking,
		room = false,
		kept,
		noPreview
	}: {
		manifest: MediaManifest;
		/** Fetch a fresh manifest (the parent then passes it in); used when a URL has expired. */
		refresh?: () => Promise<unknown>;
		/** What the file is called for this viewer (the slot name; clients never see filenames). */
		label?: string;
		/** The video frame shown (bindable). */
		frame?: number;
		/** The element that goes fullscreen. */
		stage?: HTMLDivElement;
		/** Whether the paused video frame shown is the exactly decoded one (bindable). */
		exact?: boolean;
		exactFrames?: boolean;
		overlay?: Snippet<[ContentBox]>;
		ticks?: number[];
		range?: [number, number] | null;
		onrangekey?: (which: 'in' | 'out') => void;
		pins?: PinMarker[];
		pinMode?: boolean;
		onpin?: (pin: PinData, at?: { x: number; y: number }) => void;
		onselectpin?: (id: string) => void;
		selectedPin?: string | null;
		studioTools?: boolean;
		onsavelook?: (look: { lighting: LookSetting['lighting']; exposure: number }) => Promise<unknown> | unknown;
		/** Redesign W1: taps and drags on a still or a paused frame mark it. */
		marking?: Marking;
		/** The review room's look: the picture fills the stage, quiet controls. */
		room?: boolean;
		/** The still's zoom, kept by the page across versions. */
		kept?: { zoom: number; cx: number; cy: number };
		/** Under the sentence when there is no preview: what the viewer can do instead (the file, a comment). */
		noPreview?: Snippet;
	} = $props();

	let player: VideoPlayer | undefined = $state();

	/** Pause the video and show frame `n` (deep links, the comment list). */
	export function seek(n: number) {
		player?.pause();
		player?.seekFrame(n);
	}

	/** Back to the page, where the comment is written. */
	export function leaveFullscreen(): Promise<void> {
		pseudo = false;
		return document.fullscreenElement ? document.exitFullscreen().catch(() => {}) : Promise.resolve();
	}

	let nativeFullscreen = $state(false);
	let pseudo = $state(false);
	const fullscreen = $derived(nativeFullscreen || pseudo);

	// QA3-11: a failed file says why, in the same words as the versions page (studio only:
	// clients never get a manifest for a file that is not ready).
	const notReady = $derived(
		isStudioManifest(manifest) && manifest.status !== 'ready'
			? manifest.status === 'failed' || manifest.status === 'corrupt'
				? failureSentence(manifest.status === 'corrupt' ? 'corrupt' : manifest.failure_code)
				: manifest.status === 'rejected'
					? 'This upload never finished. Upload the file again.'
					: 'This file is being prepared. It appears here when it is ready.'
			: manifest.sources.length === 0
				? isStudioManifest(manifest)
					? 'There is no preview for this file yet.'
					: // A client is told what they can still do (UI audit 23 Dec, 37).
						'There is no preview for this file yet. You can still write a general comment, or ask the studio for the file.'
				: ''
	);

	function canFullscreenElement(): boolean {
		return !!stage && typeof stage.requestFullscreen === 'function' && document.fullscreenEnabled;
	}

	async function toggleFullscreen() {
		if (pseudo) {
			pseudo = false;
			return;
		}
		if (document.fullscreenElement) {
			await document.exitFullscreen().catch(() => {});
			return;
		}
		if (canFullscreenElement()) {
			try {
				await stage!.requestFullscreen({ navigationUI: 'hide' });
				return;
			} catch {
				// Refused (e.g. inside a frame without permission): use the CSS mode instead.
			}
		}
		pseudo = true;
	}

	onMount(() => {
		const onchange = () => (nativeFullscreen = document.fullscreenElement === stage);
		document.addEventListener('fullscreenchange', onchange);
		return () => document.removeEventListener('fullscreenchange', onchange);
	});

	// The CSS mode: the page behind must not scroll, can't be reached with Tab or a screen
	// reader (`inert` on everything outside the stage, F-9), and Escape leaves it.
	$effect(() => {
		if (!pseudo || !stage) return;
		// It covers the sidebar and the phone's bottom bar too (`html[data-dialog-open]`, R8).
		const released = markDialogOpen();
		const before = document.documentElement.style.overflow;
		document.documentElement.style.overflow = 'hidden';
		const madeInert: HTMLElement[] = [];
		for (let el: HTMLElement | null = stage; el && el !== document.body; el = el.parentElement) {
			for (const sib of el.parentElement?.children ?? []) {
				if (sib !== el && sib instanceof HTMLElement && !sib.inert) {
					sib.inert = true;
					madeInert.push(sib);
				}
			}
		}
		const onkey = (e: KeyboardEvent) => {
			// An open list (quality, lighting) takes this Escape for itself.
			if (e.key === 'Escape' && !document.querySelector('.ui-panel[data-state="open"]')) pseudo = false;
		};
		window.addEventListener('keydown', onkey);
		return () => {
			released();
			document.documentElement.style.overflow = before;
			for (const el of madeInert) el.inert = false;
			window.removeEventListener('keydown', onkey);
		};
	});

	const posterUrl = $derived(manifest.poster?.url ?? null);
</script>

<div
	class="stage"
	class:fullscreen
	class:pseudo
	class:room
	bind:this={stage}
	data-testid="media-stage"
	data-kind={manifest.media_kind}
	class:shaped={manifest.media_kind === 'video' && !notReady && !fullscreen}
>
	{#key manifest.file_id}
	{#if notReady}
		<div class="empty" data-testid="no-preview">
			<p>{notReady}</p>
			{#if noPreview && manifest.sources.length === 0}{@render noPreview()}{/if}
		</div>
	{:else if manifest.media_kind === 'video' && manifest.fps && manifest.frame_count}
		<VideoPlayer
			bind:this={player}
			{marking}
			{room}
			bind:exact
			{exactFrames}
			{overlay}
			{ticks}
			{range}
			{onrangekey}
			sources={manifest.sources}
			fps={manifest.fps}
			frameCount={manifest.frame_count}
			poster={posterUrl}
			sprite={manifest.sprite ?? null}
			bind:frame
			{refresh}
			{fullscreen}
			ontogglefullscreen={toggleFullscreen}
			{label}
		/>
	{:else if manifest.media_kind === 'image'}
		<ImageViewer
			{marking}
			{room}
			{kept}
			{overlay}
			sources={manifest.sources}
			width={manifest.width}
			height={manifest.height}
			hasAlpha={manifest.has_alpha}
			{refresh}
			{fullscreen}
			ontogglefullscreen={toggleFullscreen}
			{label}
		/>
	{:else if manifest.media_kind === 'model'}
		<ModelViewer
			{room}
			sources={manifest.sources}
			poster={posterUrl}
			{refresh}
			{fullscreen}
			ontogglefullscreen={toggleFullscreen}
			{label}
			{pins}
			{pinMode}
			{onpin}
			{onselectpin}
			selected={selectedPin}
			look={manifest.model_view ?? null}
			{studioTools}
			{onsavelook}
		/>
	{:else}
		<div class="empty">
			<p>There is no preview for this kind of file.</p>
		</div>
	{/if}
	{/key}
	<!-- No watermark over a message: it covers pictures, not words (QA3-11). -->
	{#if !notReady}
		<Watermark watermark={manifest.watermark} />
	{/if}
</div>

<style>
	.stage {
		position: relative;
		height: min(70vh, 40rem);
		min-height: 16rem;
		overflow: hidden;
		border-radius: 2px;
		/* One neutral surround for image, video and 3D: a black one makes a picture look lighter. */
		background: var(--stage);
	}
	/* QA3-15: on a phone a video stage is as tall as the video's shape needs (VideoPlayer caps it). */
	@media (max-width: 767px) {
		.stage.shaped {
			height: auto;
			min-height: 0;
		}
	}
	/* The review room gives the stage its size. */
	.stage.room:not(.fullscreen) {
		height: 100%;
		min-height: 0;
		border-radius: 0;
	}
	.stage.fullscreen {
		border-radius: 0;
		border: 0;
		height: 100%;
	}
	.stage:fullscreen {
		background: #000;
		width: 100vw;
		height: 100vh;
	}
	/* Full viewport without the Fullscreen API (iOS), keeping the watermark. */
	/* Over everything of the page, the call card too (as the Fullscreen API's top layer would be;
	   the page behind is inert meanwhile); under tooltips and toasts. */
	.stage.pseudo {
		position: fixed;
		inset: 0;
		z-index: calc(var(--z-popover) + 50);
		width: 100vw;
		height: 100dvh;
		padding: env(safe-area-inset-top) env(safe-area-inset-right) env(safe-area-inset-bottom)
			env(safe-area-inset-left);
	}
	.empty {
		height: 100%;
		display: flex;
		flex-direction: column;
		align-items: center;
		justify-content: center;
		gap: var(--space-3);
		padding: var(--space-5);
		color: var(--text-2);
		text-align: center;
	}
	.empty p {
		margin: 0;
	}
</style>
