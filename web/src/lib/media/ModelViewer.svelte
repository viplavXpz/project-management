<!--
	The 3D viewer. three.js lives only in `model/core.ts`, imported here on demand, so no page
	ships it in its initial JavaScript. Needs WebGL2; without it (or if the model fails to load)
	it shows the poster, or a neutral 3D card. Orbit with drag, zoom with the wheel or pinch;
	keys: arrows orbit, + − zoom, R resets the view.

	Plan 4 Slice C: pins and the studio look. In Pin mode a click (or Enter, at the centre of
	the picture) picks the surface point and calls `onpin(pin)` with the point, the mesh, the
	camera and the look it was placed under; on a phone the precise `glb_web` geometry is
	loaded first (D12). `pins` are drawn as numbered badges; `selected` flies the camera to that
	pin's view (instantly under reduced motion). The studio gets an extra toolbar (clay,
	wireframe, lighting, exposure and a save button for what clients see); clients never do.
-->
<script lang="ts">
	import { onMount, tick } from 'svelte';
	import Select from '$lib/ui/Select.svelte';
	import { modelSources } from './player';
	import type { MediaSource } from './types';
	import type { Viewer } from './model/core';
	import { LIGHTINGS, LIGHTING_LABEL, clampExposure, MAX_EXPOSURE, MIN_EXPOSURE } from './model/look-constants';
	import { makePin, precisePick, validatePin, type LookSetting, type PinData, type PinMarker } from '../review/pins';

	let {
		sources,
		poster = null,
		refresh,
		fullscreen = false,
		ontogglefullscreen,
		label = '3D model',
		pins = [],
		pinMode = false,
		onpin,
		onselectpin,
		selected = null,
		look = null,
		studioTools = false,
		onsavelook,
		room = false
	}: {
		sources: MediaSource[];
		poster?: string | null;
		refresh?: () => Promise<unknown>;
		fullscreen?: boolean;
		ontogglefullscreen?: () => void;
		label?: string;
		pins?: PinMarker[];
		/** The next click (or Enter) places a pin. */
		pinMode?: boolean;
		onpin?: (pin: PinData, at?: { x: number; y: number }) => void;
		onselectpin?: (id: string) => void;
		/** The id of the pin to fly to. */
		selected?: string | null;
		/** The look the studio chose for clients (the manifest model_view). */
		look?: { lighting: string; exposure: number } | null;
		/** Studio only: clay, wireframe, lighting, exposure and saving the client view. */
		studioTools?: boolean;
		/** Save the lighting and exposure as what clients see. */
		onsavelook?: (look: { lighting: LookSetting['lighting']; exposure: number }) => Promise<unknown> | unknown;
		room?: boolean;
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
	let overlay: HTMLDivElement | undefined = $state();
	let urls: { src: string; mobileSrc: string | null } | null = null;
	/** The `glb_web` rendition id pins are stored against (the manifest names it). */
	const webRendition = $derived(sources.find((x) => x.rendition === 'glb_web')?.rendition_id ?? null);
	let mode = $state<LookSetting['mode']>('shaded');
	let lighting = $state<LookSetting['lighting']>('studio');
	let exposure = $state(1);
	let savingLook = $state(false);
	/** The camera as last drawn, mirrored to `data-camera` (browser tests read the view back). */
	let camera = $state('');
	/** Which geometry is shown: `web`, or `mobile` on a phone (pins then use the precise one). */
	let source = $state('');
	// The studio controls start from what clients see.
	$effect(() => {
		if (!look) return;
		lighting = (LIGHTINGS as readonly string[]).includes(look.lighting) ? (look.lighting as LookSetting['lighting']) : 'studio';
		exposure = clampExposure(look.exposure);
	});
	const reduceMotion = () => typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;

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
			urls = modelSources(sources);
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
				const v = await core.createViewer(canvas!, {
					src: urls.src,
					mobileSrc: urls.mobileSrc,
					overlay,
					onview: (v) => (camera = JSON.stringify(v)),
					onpinselect: (id) => onselectpin?.(id),
					look: {
						mode,
						lighting: studioTools ? lighting : ((look?.lighting as LookSetting['lighting']) ?? 'studio'),
						exposure: studioTools ? exposure : (look?.exposure ?? 1)
					}
				});
				if (cancelled) {
					v.dispose();
					return;
				}
				viewer = v;
				phase = 'ready';
				source = urls?.mobileSrc && v.loadedSrc === urls.mobileSrc ? 'mobile' : 'web';
				viewer.setPins(pins);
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

	// The badges follow the comments.
	$effect(() => {
		const list = pins.map((p) => ({ ...p, selected: p.id === selected }));
		if (phase === 'ready') viewer?.setPins(list);
	});

	// A selected pin flies the camera to the view it was placed from.
	let flownTo: string | null = null;
	$effect(() => {
		const id = selected;
		if (phase !== 'ready' || !viewer) return;
		if (id === flownTo) return;
		flownTo = id;
		const m = pins.find((p) => p.id === id);
		if (!m) return;
		void viewer.flyTo({ eye: m.pin.eye, target: m.pin.target, fov: m.pin.fov }, { instant: reduceMotion() });
		status = `Showing ${m.label}.`;
	});

	// The look follows the controls (studio) or the saved look arriving (everyone).
	$effect(() => {
		if (phase !== 'ready') return;
		if (studioTools) viewer?.setLook({ mode, lighting, exposure });
		else if (look) viewer?.setLook({ lighting: look.lighting as LookSetting['lighting'], exposure: look.exposure });
	});

	async function place(clientX: number, clientY: number, centre = false) {
		if (!viewer || !pinMode) return;
		const v = viewer;
		if (!webRendition) {
			status = 'This model cannot be pinned yet.';
			return;
		}
		const phone = !!urls?.mobileSrc && v.loadedSrc === urls.mobileSrc;
		if (phone) status = 'Getting the precise surface…';
		const at = (proxy: boolean) => (centre ? v.pickCentre({ proxy }) : v.pick(clientX, clientY, { proxy }));
		const { pick, approximate } = await precisePick({
			phone,
			loadProxy: () => v.loadPickProxy(urls!.src),
			pickProxy: () => at(true),
			pickDisplayed: () => at(false)
		});
		if (!pick) {
			status = 'Nothing to pin there. Click on the model.';
			return;
		}
		const pin = makePin(pick, v.view(), webRendition, v.look, approximate);
		if (validatePin(pin) !== 'ok') {
			status = 'That point cannot be pinned.';
			return;
		}
		status = approximate ? 'Pin placed (approximate on this device).' : 'Pin placed.';
		const r = canvas?.getBoundingClientRect();
		onpin?.(pin, centre ? { x: (r?.left ?? 0) + (r?.width ?? 0) / 2, y: (r?.top ?? 0) + (r?.height ?? 0) / 2 } : { x: clientX, y: clientY });
	}

	let down: { x: number; y: number } | null = null;
	function onpointerdown(e: PointerEvent) {
		down = pinMode ? { x: e.clientX, y: e.clientY } : null;
	}
	function onpointerup(e: PointerEvent) {
		const d = down;
		down = null;
		// A click, not an orbit: the pointer barely moved.
		if (d && Math.hypot(e.clientX - d.x, e.clientY - d.y) < 6) void place(e.clientX, e.clientY);
	}

	async function saveLook() {
		if (!onsavelook || savingLook) return;
		savingLook = true;
		try {
			await onsavelook({ lighting, exposure });
		} finally {
			savingLook = false;
		}
	}

	function fallback(text: string) {
		phase = 'fallback';
		reason = text;
		status = text;
	}

	function onkeydown(e: KeyboardEvent) {
		if (!viewer) return;
		let handled = true;
		switch (e.key) {
			case 'Enter':
				if (pinMode) void place(0, 0, true);
				else handled = false;
				break;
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

<div
	class="viewer"
	class:room
	data-testid="model-viewer"
	data-state={phase}
	data-camera={camera}
	data-source={source}
	data-pin-mode={pinMode ? 'true' : 'false'}
>
	<div class="screen">
		{#if phase !== 'fallback'}
			<!-- A focusable orbit surface: it takes the arrow, + − and R keys itself. -->
			<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
			<div
				class="surface"
				tabindex="0"
				role="application"
				aria-label={`${label}. Arrow keys orbit, plus and minus zoom, R resets the view.${pinMode ? ' Pin mode: press Enter to pin the centre of the picture.' : ''}`}
				class:pinning={pinMode}
				{onkeydown}
				{onpointerdown}
				{onpointerup}
			>
				{#key generation}
					<canvas bind:this={canvas} aria-hidden="true"></canvas>
				{/key}
				<div class="pins" bind:this={overlay} data-testid="pin-layer"></div>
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
					<button type="button" class="btn quiet small" onclick={retry} data-testid="model-retry">Try again</button>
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
			<button type="button" class="btn quiet small" disabled={phase !== 'ready'} onclick={reset}>Reset view</button>
		</div>
		{#if studioTools}
			<div class="group tools" role="group" aria-label="Studio look" data-testid="studio-tools">
				<button
					type="button"
					class="btn quiet small"
					aria-pressed={mode === 'clay'}
					disabled={phase !== 'ready'}
					onclick={() => (mode = mode === 'clay' ? 'shaded' : 'clay')}>Clay</button
				>
				<button
					type="button"
					class="btn quiet small"
					aria-pressed={mode === 'wireframe'}
					disabled={phase !== 'ready'}
					onclick={() => (mode = mode === 'wireframe' ? 'shaded' : 'wireframe')}>Wireframe</button
				>
				<div class="inline lighting">
					{#if fullscreen}
						<!-- A list in the page's body is hidden while the stage is fullscreen: the browser's own list shows. -->
						<select class="input" aria-label="Lighting" bind:value={lighting} disabled={phase !== 'ready'} data-testid="lighting-select">
							{#each LIGHTINGS as l (l)}<option value={l}>{LIGHTING_LABEL[l]}</option>{/each}
						</select>
					{:else}
						<Select
							id="lighting-select"
							label="Lighting"
							value={lighting}
							onValueChange={(v) => (lighting = v as LookSetting['lighting'])}
							disabled={phase !== 'ready'}
							options={LIGHTINGS.map((l) => ({ value: l, label: LIGHTING_LABEL[l] }))}
						/>
					{/if}
				</div>
				<label class="inline">
					<span>Exposure</span>
					<input
						type="range"
						min={MIN_EXPOSURE}
						max={MAX_EXPOSURE}
						step="0.05"
						bind:value={exposure}
						disabled={phase !== 'ready'}
						data-testid="exposure-slider"
					/>
				</label>
				{#if onsavelook}
					<button
						type="button"
						class="btn quiet small"
						aria-disabled={savingLook ? 'true' : undefined}
						disabled={phase !== 'ready'}
						onclick={saveLook}
						data-testid="save-look">Save as the client's view</button
					>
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
		background: var(--stage);
	}
	.surface {
		position: relative;
		width: 100%;
		height: 100%;
	}
	.surface.pinning canvas {
		cursor: crosshair;
	}
	.pins {
		position: absolute;
		inset: 0;
		overflow: hidden;
		pointer-events: none;
	}
	.tools {
		flex-wrap: wrap;
	}
	.lighting {
		width: 9rem;
	}
	.inline {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		color: var(--text-2);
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
	.room .bar {
		padding: 0;
		background: var(--stage);
		justify-content: flex-start;
	}
	.room .bar > .ctl:last-child {
		margin-left: auto;
	}
	.room .ctl,
	.room .bar .quiet:not([aria-pressed='true']) {
		border-color: transparent;
	}
	@media (max-width: 767px), (max-height: 479px) {
		.room .bar {
			padding: 0 var(--space-2);
			flex-wrap: nowrap;
			overflow-x: auto;
		}
		.room .group,
		.room .tools {
			flex: none;
			flex-wrap: nowrap;
		}
	}
	.ctl svg {
		width: 22px;
		height: 22px;
		fill: currentColor;
	}
</style>
