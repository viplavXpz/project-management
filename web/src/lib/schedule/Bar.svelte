<script lang="ts">
	/**
	 * One bar on the timeline: a button with the full accessible name (D14), positioned by the
	 * row. Colour is never the only signal: the project code is text on the bar, finished work
	 * says "Done", double-booked work carries a red edge and says so in its name.
	 *
	 * The visible text sits over the button, outside it: the button's name is the full sentence
	 * and holds no text of its own to contradict it (WCAG 2.5.3, label in name).
	 */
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
		onfocusbar
	}: {
		bar: BarModel;
		left: number;
		width: number;
		top: number;
		/** The one bar of the timeline in the tab order (roving focus). */
		focusable: boolean;
		clippedStart?: boolean;
		clippedEnd?: boolean;
		onopen: (bar: BarModel, el: HTMLElement) => void;
		onfocusbar: (bar: BarModel) => void;
	} = $props();

	const colour = $derived(projectColour(bar.projectId));
	const text = $derived(
		width >= 90 ? `${bar.projectCode} · ${bar.name}` : width >= 34 ? bar.projectCode : ''
	);
</script>

<button
	type="button"
	class="bar {bar.kind}"
	class:done={bar.done}
	class:double={bar.doubleBooked}
	class:clip-start={clippedStart}
	class:clip-end={clippedEnd}
	data-bar
	data-key={bar.key}
	data-id={bar.id}
	tabindex={focusable ? 0 : -1}
	aria-label={bar.label}
	style="left:{left}px;width:{width}px;top:{top}px;--bar-bg:{colour.bg}"
	onclick={(e) => onopen(bar, e.currentTarget)}
	onfocus={() => onfocusbar(bar)}
></button>
{#if bar.kind !== 'band' && text}
	<span
		class="text"
		class:done={bar.done}
		aria-hidden="true"
		style="left:{left}px;width:{width}px;top:{top}px;--bar-text:{colour.text}"
	>
		{#if bar.done}<span class="tag">Done</span>{/if}{#if bar.pendingChange}<span class="tag">⧗</span>{/if}{text}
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
	.bar.done {
		background: var(--surface-3);
		border-color: var(--border);
	}
	.bar.double {
		box-shadow: inset 0 -4px 0 0 var(--danger);
	}
	.bar:focus-visible {
		outline: 3px solid var(--text-strong);
		outline-offset: 1px;
		z-index: 2;
	}
	.text {
		position: absolute;
		height: 24px;
		padding: 0 6px;
		color: var(--bar-text);
		font-size: 0.78rem;
		font-weight: 600;
		line-height: 24px;
		overflow: hidden;
		white-space: nowrap;
		text-overflow: ellipsis;
		pointer-events: none;
		z-index: 1;
	}
	.text.done {
		color: var(--text);
	}
	.tag {
		margin-right: 4px;
		font-weight: 700;
	}
</style>
