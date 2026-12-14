<script lang="ts">
	/**
	 * One bar on the timeline: a button with the full accessible name (D14), positioned by the
	 * row. Colour is never the only signal: the bar's name is text on it, with its project's, finished work
	 * says "Done", double-booked work carries a red edge and says so in its name.
	 *
	 * The visible text sits over the button, outside it: the button's name is the full sentence
	 * and holds no text of its own to contradict it (WCAG 2.5.3, label in name).
	 */
	import Icon from '$lib/ui/Icon.svelte';
	import { HOURGLASS } from '$lib/ui/icons';
	import { projectColour } from './colour';
	import type { BarModel } from './layout';

	let {
		bar,
		left,
		width,
		top,
		focusable,
		clippedStart = false,
		clippedEnd = false,
		onopen,
		onfocusbar,
		onpress,
		drag = null,
		saving = false,
		dy = 0,
		labelMax,
		byPerson = false
	}: {
		bar: BarModel;
		/** A person's row: the bar also says which project it is. */
		byPerson?: boolean;
		left: number;
		width: number;
		top: number;
		/** The one bar of the timeline in the tab order (roving focus). */
		focusable: boolean;
		clippedStart?: boolean;
		clippedEnd?: boolean;
		onopen: (bar: BarModel, el: HTMLElement) => void;
		onfocusbar: (bar: BarModel) => void;
		/** A pointer went down on the body or an edge (mode), on a bar that may be dragged. */
		onpress?: (e: PointerEvent, bar: BarModel, mode: 'shift' | 'start' | 'end') => void;
		/** This bar is being dragged (or saved after a drop). */
		drag?: { mode: string; start: string; end: string } | null;
		saving?: boolean;
		dy?: number;
		/** The width of the bar still in view when it starts left of the view: the name is cut to it. */
		labelMax?: number;
	} = $props();

	const EDGE = 8;
	function press(e: PointerEvent) {
		if (!onpress || !bar.editable) return;
		const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
		const x = e.clientX - rect.left;
		const edge = Math.min(EDGE, rect.width / 3);
		const mode = rect.width < 24 ? 'shift' : x <= edge ? 'start' : x >= rect.width - edge ? 'end' : 'shift';
		onpress(e, bar, mode);
	}

	const colour = $derived(projectColour(bar.projectId));
	const text = $derived(
		width >= 34 ? (width >= 160 && byPerson ? `${bar.name}, ${bar.projectName}` : bar.name) : ''
	);
	// A bar too narrow to carry its name says it in a tooltip (the year zoom).
	const tip = $derived(width < 90 && bar.kind !== 'band' ? bar.label : undefined);
</script>

<button
	type="button"
	class="bar {bar.kind}"
	class:done={bar.done}
	class:double={bar.doubleBooked}
	class:past-access={bar.pastAccess}
	class:clip-start={clippedStart}
	class:clip-end={clippedEnd}
	class:draggable={!!onpress && bar.editable}
	class:dragging={!!drag}
	class:saving
	data-bar
	data-dragging={drag ? '' : undefined}
	data-key={bar.key}
	data-id={bar.id}
	tabindex={focusable ? 0 : -1}
	aria-label={bar.label}
	title={tip}
	style="left:{left}px;width:{width}px;top:{top}px;--bar-bg:{colour.bg};{dy ? `transform:translateY(${dy}px);` : ''}"
	onpointerdown={press}
	onclick={(e) => onopen(bar, e.currentTarget)}
	onfocus={() => onfocusbar(bar)}
></button>
{#if bar.kind !== 'band' && text}
	<span
		class="text"
		class:done={bar.done}
		aria-hidden="true"
		style="left:{left}px;width:{width}px;top:{top}px;--bar-text:{colour.text};{dy ? `transform:translateY(${dy}px);` : ''}"
	>
		<span class="inner" style:max-width={labelMax !== undefined ? `${labelMax}px` : undefined} style:display={labelMax !== undefined && labelMax < 28 ? 'none' : undefined}>{#if saving}<span class="tag">Saving…</span>{/if}{#if bar.done}<span class="tag">Done</span>{/if}{#if bar.pastAccess}<span class="tag">Past access</span>{/if}{#if bar.pendingChange}<span class="tag"><Icon path={HOURGLASS} size={12} /></span>{/if}{text}</span>
	</span>
{/if}

<style>
	.bar {
		position: absolute;
		height: 24px;
		min-width: 4px;
		padding: 0;
		border: 1px solid rgba(0, 0, 0, 0.35);
		border-radius: 6px;
		background: var(--bar-bg);
		cursor: pointer;
	}
	.bar.band {
		height: 10px;
		margin-top: 7px;
		border-radius: 3px;
		opacity: 0.75;
	}
	.bar.task {
		border-radius: 4px;
	}
	.bar.clip-start {
		border-top-left-radius: 0;
		border-bottom-left-radius: 0;
		border-left-style: dashed;
	}
	.bar.clip-end {
		border-top-right-radius: 0;
		border-bottom-right-radius: 0;
		border-right-style: dashed;
	}
	.bar.draggable {
		cursor: grab;
	}
	@media (pointer: fine) {
		.bar.draggable {
			touch-action: none;
		}
	}
	.bar.dragging {
		z-index: 5;
		cursor: grabbing;
		outline: 2px dashed var(--text-strong);
		opacity: 0.9;
	}
	.bar.saving {
		outline: 2px dashed var(--text-2);
	}
	.bar.done {
		background: var(--surface-3);
		border-color: var(--border);
	}
	.bar.double {
		box-shadow: inset 0 -4px 0 0 var(--danger);
	}
	/* A freelancer's job that runs past their access end: an amber edge, never colour alone (the row says it too). */
	.bar.past-access {
		border: 2px dashed var(--warning);
	}
	.bar:focus-visible {
		outline: 3px solid var(--text-strong);
		outline-offset: 1px;
		z-index: 2;
	}
	.text {
		position: absolute;
		height: 24px;
		color: var(--bar-text);
		font-size: 12px;
		font-weight: 600;
		line-height: 24px;
		/* `clip`, not `hidden`: a scroll container would stop the label sticking to the timeline. */
		overflow: clip;
		white-space: nowrap;
		pointer-events: none;
		z-index: 1;
	}
	/* A bar that starts left of the view keeps its name in view, just right of the name column. */
	.inner {
		position: sticky;
		left: calc(var(--name-w, 0px) + 6px);
		display: block;
		box-sizing: border-box;
		max-width: calc(100% - 6px);
		padding: 0 6px 0 0;
		margin-left: 6px;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.text.done {
		color: var(--text);
	}
	.tag {
		margin-right: 4px;
		font-weight: 700;
	}
</style>
