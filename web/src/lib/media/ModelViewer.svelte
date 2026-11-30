<!--
	The 3D viewer. three.js lives only in `model/core.ts`, imported here on demand, so no page
	ships it in its initial JavaScript. Needs WebGL2; without it (or if the model fails to load)
	it shows the poster, or a neutral 3D card. Orbit with drag, zoom with the wheel or pinch;
	keys: arrows orbit, + − zoom, R resets the view.
-->
<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { modelSources } from './player';
	import type { MediaSource } from './types';
	import type { Viewer } from './model/core';

	let {
		sources,
		poster = null,
		refresh,
		fullscreen = false,
		ontogglefullscreen,
		label = '3D model'
	}: {
		sources: MediaSource[];
		poster?: string | null;
		refresh?: () => Promise<unknown>;
		fullscreen?: boolean;
		ontogglefullscreen?: () => void;
		label?: string;
	} = $props();

	let canvas: HTMLCanvasElement | undefined = $state();
	let phase = $state<'loading' | 'ready' | 'fallback'>('loading');
	let reason = $state('');
	let status = $state('Loading the 3D model…');
	let viewer: Viewer | null = null;
	let retried = false;
	/** Bumped to build a fresh canvas (a lost WebGL context can't be used again, F-10). */
	let generation = $state(0);
	/** Whether the fallback offers to try again (after a lost context). */
	let canRetry = $state(false);
	let restart: (() => void) | null = null;

	const STEP = Math.PI / 24;

	/** Try again on a new canvas (the person pressed Try again, or the context came back). */
	async function retry() {
		canRetry = false;
		phase = 'loading';
		status = 'Loading the 3D model…';
		generation += 1;
		await tick();
		restart?.();
	}

	onMount(() => {
		let cancelled = false;
		let observer: ResizeObserver | undefined;
		let lostTimer: ReturnType<typeof setTimeout> | undefined;
		let unwatch: (() => void) | undefined;
		/** A lost GPU context (driver reset, too many contexts, or forced): rebuild the viewer
		 *  once it is restored, or offer Try again if it doesn't come back. */
		const watchContext = (el: HTMLCanvasElement) => {
			const onlost = (e: Event) => {
				e.preventDefault();
				observer?.disconnect();
				viewer?.dispose();
				viewer = null;
				phase = 'loading';
				status = 'The 3D view was interrupted. Restoring it…';
				clearTimeout(lostTimer);
				lostTimer = setTimeout(() => {
					if (cancelled) return;
					canRetry = true;
					fallback('The 3D view was interrupted and did not come back.');
				}, 4000);
			};
			const onrestored = () => {
				clearTimeout(lostTimer);
				if (!cancelled) void retry();
			};
			el.addEventListener('webglcontextlost', onlost);
			el.addEventListener('webglcontextrestored', onrestored);
			return () => {
				el.removeEventListener('webglcontextlost', onlost);
				el.removeEventListener('webglcontextrestored', onrestored);
			};
		};
		const start = async () => {
			unwatch?.();
			unwatch = canvas ? watchContext(canvas) : undefined;
			const urls = modelSources(sources);
			if (!urls) {
				fallback('This model has no web preview yet.');
				return;
			}
			const core = await import('./model/core');
			if (cancelled) return;
			if (!core.hasWebGL2()) {
				fallback('This browser cannot show 3D models (WebGL 2 is not available).');
				return;
			}
			try {
				const v = await core.createViewer(canvas!, { src: urls.src, mobileSrc: urls.mobileSrc });
				if (cancelled) {
					v.dispose();
					return;
				}
				viewer = v;
				phase = 'ready';
				status = 'The 3D model is ready. Drag or use the arrow keys to orbit.';
				observer = new ResizeObserver(() => viewer?.resize());
				observer.observe(canvas!);
			} catch {
				if (cancelled) return;
				// An expired URL looks like a failed load: one fresh manifest, then try again.
				if (refresh && !retried) {
					retried = true;
					try {
						await refresh();
						await new Promise((r) => setTimeout(r, 0));
						if (!cancelled) return start();
					} catch {
						// Fall through to the fallback.
					}
				}
				fallback('The 3D model could not be loaded.');
			}
		};
		restart = () => void start();
		void start();
		return () => {
			cancelled = true;
			restart = null;
			clearTimeout(lostTimer);
			unwatch?.();
			observer?.disconnect();
			viewer?.dispose();
			viewer = null;
		};
	});

	function fallback(text: string) {
		phase = 'fallback';
		reason = text;
		status = text;
	}

	function onkeydown(e: KeyboardEvent) {
		if (!viewer) return;
		let handled = true;
		switch (e.key) {
			case 'ArrowLeft':
				viewer.orbit(STEP, 0);
				break;
			case 'ArrowRight':
				viewer.orbit(-STEP, 0);
				break;
			case 'ArrowUp':
				viewer.orbit(0, -STEP);
				break;
			case 'ArrowDown':
				viewer.orbit(0, STEP);
				break;
			case '+':
			case '=':
				viewer.zoom(0.8);
				break;
			case '-':
			case '_':
				viewer.zoom(1.25);
				break;
			case 'r':
			case 'R':
				reset();
				break;
			default:
				handled = false;
		}
		if (handled) e.preventDefault();
	}

	function reset() {
		viewer?.resetView();
		status = 'View reset.';
	}
</script>

<div class="viewer" data-testid="model-viewer" data-state={phase}>
	<div class="screen">
		{#if phase !== 'fallback'}
			<!-- A focusable orbit surface: it takes the arrow, + − and R keys itself. -->
			<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
			<div
				class="surface"
				tabindex="0"
				role="application"
				aria-label={`${label}. Arrow keys orbit, plus and minus zoom, R resets the view.`}
				{onkeydown}
			>
				{#key generation}
					<canvas bind:this={canvas} aria-hidden="true"></canvas>
				{/key}
			</div>
			{#if phase === 'loading'}
				<p class="note" aria-hidden="true">Loading the 3D model…</p>
			{/if}
		{:else}
			<div class="fallback" data-testid="model-fallback">
				{#if poster}
					<img src={poster} alt={`Preview of ${label}`} crossorigin="anonymous" />
				{:else}
					<svg viewBox="0 0 48 48" aria-hidden="true">
						<path d="M24 4 6 14v20l18 10 18-10V14zm0 4.6L37.2 16 24 23.4 10.8 16zM10 19.4l12 6.7v13.3l-12-6.7zm16 20V26.1l12-6.7v13.3z" />
					</svg>
				{/if}
				<p>{reason}</p>
				{#if canRetry}
					<button type="button" class="btn secondary small" onclick={retry} data-testid="model-retry">Try again</button>
				{/if}
			</div>
		{/if}
	</div>
	<div class="bar">
		<div class="group">
			<button type="button" class="ctl" aria-label="Zoom out" disabled={phase !== 'ready'} onclick={() => viewer?.zoom(1.25)}>
				<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 11h14v2H5z" /></svg>
			</button>
			<button type="button" class="ctl" aria-label="Zoom in" disabled={phase !== 'ready'} onclick={() => viewer?.zoom(0.8)}>
				<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M11 5h2v6h6v2h-6v6h-2v-6H5v-2h6z" /></svg>
			</button>
			<button type="button" class="btn secondary small" disabled={phase !== 'ready'} onclick={reset}>Reset view</button>
		</div>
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
	.screen {
		position: relative;
		flex: 1;
		min-height: 0;
		background: #262626;
	}
	.surface {
		width: 100%;
		height: 100%;
	}
	canvas {
		display: block;
		width: 100%;
		height: 100%;
		touch-action: none;
		cursor: grab;
	}
	.note {
		position: absolute;
		inset: 0;
		display: flex;
		align-items: center;
		justify-content: center;
		margin: 0;
		color: var(--text-2);
	}
	.fallback {
		height: 100%;
		display: flex;
		flex-direction: column;
		align-items: center;
		justify-content: center;
		gap: var(--space-3);
		padding: var(--space-5);
		text-align: center;
		color: var(--text-2);
	}
	.fallback img {
		max-width: 100%;
		max-height: 70%;
		object-fit: contain;
	}
	.fallback svg {
		width: 72px;
		height: 72px;
		fill: var(--text-2);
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
	.ctl:disabled {
		opacity: 0.45;
		cursor: not-allowed;
	}
	.ctl svg {
		width: 22px;
		height: 22px;
		fill: currentColor;
	}
</style>
