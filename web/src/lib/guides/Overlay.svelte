<script lang="ts">
	/**
	 * Overlay: draws the walk-through on screen (`guides.active`) over the page (AI helper design
	 * 5.4). It dims the page, cuts a clear window round the step's target, and draws a numbered note
	 * with an arrow. Mounted once by the app layout. The page under the dim stays usable: the
	 * person may click the real button through the window. A step may point into an open dialog:
	 * the dialog stops trapping focus while a walk-through is on screen, so the note stays reachable.
	 */
	import { goto } from '$app/navigation';
	import { navigating, page } from '$app/state';
	import { tick, untrack } from 'svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { CLOSE } from '$lib/ui/icons';
	import { MARGIN, NOTE_H, NOTE_W, PHONE, cutout, type Box } from './geometry';
	import { guides, pathFor, routeMatches } from './run.svelte';

	const PAD = 8;

	let vw = $state(0);
	let vh = $state(0);
	let box = $state.raw<Box | null>(null);
	let noteH = $state(NOTE_H);
	let note = $state<HTMLElement>();

	const step = $derived(guides.current);
	const layout = $derived(box && vw > 0 ? cutout(box, { w: vw, h: vh }, PAD, { w: NOTE_W, h: noteH }) : null);
	// No target yet (or none at all): the note alone, in the middle (a bottom sheet on a phone).
	const alone = $derived.by(() => {
		const phone = vw < PHONE;
		const w = phone ? vw - 2 * MARGIN : Math.min(NOTE_W, vw - 2 * MARGIN);
		return { x: phone ? MARGIN : (vw - w) / 2, y: phone ? vh - MARGIN - noteH : Math.max(MARGIN, (vh - noteH) / 2), w };
	});
	const place = $derived(layout && !guides.missing ? layout.note : alone);

	const reduceMotion = () => typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;

	function measure() {
		vw = document.documentElement.clientWidth;
		vh = document.documentElement.clientHeight;
		const r = guides.target?.getBoundingClientRect();
		box = r && (r.width > 0 || r.height > 0) ? { left: r.left, top: r.top, width: r.width, height: r.height } : null;
	}

	let frame = 0;
	function remeasure() {
		cancelAnimationFrame(frame);
		frame = requestAnimationFrame(measure);
	}

	// A new target: bring it into view (above the sheet on a phone), then measure.
	$effect(() => {
		const el = guides.target;
		if (!guides.active) return;
		untrack(() => {
			measure();
			if (!el) return;
			const r = el.getBoundingClientRect();
			const bottom = vw < PHONE ? vh - noteH - 2 * MARGIN : vh;
			if (r.top < 0 || r.bottom > bottom || r.left < 0 || r.right > vw) {
				el.scrollIntoView({ block: 'center', inline: 'nearest', behavior: reduceMotion() ? 'auto' : 'smooth' });
			}
		});
		if (!el) return;
		const sizes = new ResizeObserver(remeasure);
		sizes.observe(el);
		sizes.observe(document.body);
		return () => sizes.disconnect();
	});

	// While one is on screen: follow scrolling (any scroller), resizing, and a sheet that has slid
	// into place (More, opened for a step on a menu item, moves its items as it comes in).
	$effect(() => {
		if (!guides.active) return;
		addEventListener('scroll', remeasure, { capture: true, passive: true });
		addEventListener('resize', remeasure);
		addEventListener('animationend', remeasure, { capture: true });
		addEventListener('transitionend', remeasure, { capture: true });
		return () => {
			removeEventListener('scroll', remeasure, { capture: true });
			removeEventListener('resize', remeasure);
			removeEventListener('animationend', remeasure, { capture: true });
			removeEventListener('transitionend', remeasure, { capture: true });
			cancelAnimationFrame(frame);
		};
	});

	// A step on another page: go there, the project's id taken from the current address.
	$effect(() => {
		const s = step;
		if (!s) return;
		untrack(() => {
			if (routeMatches(s.page, page.route.id)) return;
			const path = pathFor(s.page, page.params);
			if (path && path !== page.url.pathname) void goto(path);
		});
	});

	// A page loading (a slow server): the step's target is not "missing" until it has loaded.
	$effect(() => {
		guides.pageLoading(navigating.to !== null);
	});

	// Each step: focus goes to the note (it goes back where it was when the walk-through ends).
	$effect(() => {
		if (!guides.active) return;
		void guides.step;
		void tick().then(() => note?.focus({ preventScroll: true }));
	});

	// Escape ends only the walk-through: caught on the window before an open dialog, menu or
	// combobox sees it (an open dialog also stops trapping focus meanwhile, see ui/Dialog.svelte).
	$effect(() => {
		if (!guides.active) return;
		return guides.listen(window);
	});
</script>

{#if guides.active && step}
	<div class="guide">
		<svg class="dim" aria-hidden="true" focusable="false">
			<defs>
				<mask id="guide-hole">
					<rect width="100%" height="100%" fill="white" />
					{#if layout && !guides.missing}
						<rect x={layout.hole.x} y={layout.hole.y} width={layout.hole.w} height={layout.hole.h} rx={PAD} fill="black" />
					{/if}
				</mask>
				<marker id="guide-tip" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="8" markerHeight="8" orient="auto-start-reverse">
					<path d="M0 0L10 5L0 10z" class="tip" />
				</marker>
			</defs>
			<rect class="scrim" width="100%" height="100%" mask="url(#guide-hole)" />
			{#if layout && !guides.missing}
				<rect class="ring" x={layout.hole.x} y={layout.hole.y} width={layout.hole.w} height={layout.hole.h} rx={PAD} />
				<line class="arrow" x1={layout.arrow.from.x} y1={layout.arrow.from.y} x2={layout.arrow.to.x} y2={layout.arrow.to.y} marker-end="url(#guide-tip)" />
			{/if}
		</svg>

		<div
			class="note"
			role="dialog"
			aria-label={guides.guide?.title}
			aria-describedby="guide-text"
			tabindex="-1"
			bind:this={note}
			bind:offsetHeight={noteH}
			style:left="{place.x}px"
			style:top="{place.y}px"
			style:width="{place.w}px"
		>
			<div class="head">
				<p class="count num">{guides.step + 1} of {guides.count}</p>
				<button type="button" class="btn icon" aria-label="Close" onclick={() => guides.stop()}><Icon path={CLOSE} /></button>
			</div>
			<!-- One live element, so a step's text and the missing message are both read out. -->
			<p id="guide-text" class="text" aria-live="polite">
				{guides.missing ? "This isn't on your screen. You may not have access to it." : step.text}
			</p>
			{#if guides.missing}
				<div class="actions">
					<button type="button" class="btn" onclick={() => guides.stop()}>Done</button>
				</div>
			{:else}
				<div class="actions">
					{#if guides.step > 0}
						<button type="button" class="btn quiet" onclick={() => guides.back()}>Back</button>
					{/if}
					<button type="button" class="btn" onclick={() => guides.next()}>{guides.last ? 'Done' : 'Next'}</button>
				</div>
			{/if}
		</div>
	</div>
{/if}

<style>
	.guide {
		position: fixed;
		inset: 0;
		z-index: var(--z-guide);
		/* The page stays usable under the dim; only the note takes clicks. */
		pointer-events: none;
	}
	.dim {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
		animation: ui-fade-in 120ms ease-out;
	}
	.scrim {
		fill: var(--scrim);
	}
	.ring {
		fill: none;
		stroke: var(--focus);
		stroke-width: 2;
	}
	.arrow {
		stroke: var(--text-strong);
		stroke-width: 2;
	}
	.tip {
		fill: var(--text-strong);
	}
	.note {
		position: absolute;
		pointer-events: auto;
		max-height: calc(100% - 2 * var(--space-4));
		overflow-y: auto;
		padding: var(--space-3) var(--space-4) var(--space-4);
		background: var(--surface-1);
		color: var(--text);
		border: 1px solid transparent; /* shows in forced colours */
		border-radius: var(--radius-card);
		box-shadow: var(--shadow-float);
		transition:
			top var(--slide),
			left var(--slide);
		animation: ui-pop-in 140ms ease-out;
	}
	.note:focus {
		outline: none;
	}
	.note:focus-visible {
		outline: 2px solid var(--focus);
		outline-offset: 2px;
	}
	.head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		margin-right: calc(-1 * var(--space-2));
	}
	.count {
		margin: 0;
		font: var(--t-label);
		color: var(--text-2);
	}
	.text {
		margin: var(--space-1) 0 var(--space-4);
		color: var(--text-strong);
	}
	.actions {
		display: flex;
		justify-content: flex-end;
		gap: var(--space-2);
	}
	@media (prefers-reduced-motion: reduce) {
		.dim,
		.note {
			animation: none;
			transition: none;
		}
	}
</style>
