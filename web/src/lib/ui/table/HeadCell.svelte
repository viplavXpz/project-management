<script lang="ts" generics="Row">
	/**
	 * One column heading: click sorts (up, down, off), the small menu, the edge that resizes
	 * (drag it; from the keyboard the menu's Wider and Narrower), and the heading itself can be
	 * dragged onto another to reorder (the Columns list does it by keyboard).
	 *
	 * Review 13.1: none of its controls is a Tab stop of its own. The grid is one Tab stop; Up from
	 * the first row reaches the headings, Left and Right move along them, Down goes back to the rows
	 * (DataTable's `headKey`). Every control carries `data-head-key` for that.
	 */
	import Icon from '../Icon.svelte';
	import { CHEVRON_DOWN, CHEVRON_UP } from '../icons';
	import { MAX_WIDTH, type ColumnDef, clampWidth, stepWidth } from './columns';
	import ColumnMenu from './ColumnMenu.svelte';
	import { resizeKey } from './keys';
	import type { ViewSort } from './view';

	let { column, width, base, sort, sortEnabled, canHide, sticky = null, onsort, onfilter, onhide, onresize, onreorder }: {
		column: ColumnDef<Row>;
		/** The width drawn (the table may fill or squeeze it). */
		width: number;
		/** The column's own width: resizing starts from this, not from the drawn one. */
		base: number;
		sort: ViewSort | null;
		sortEnabled: boolean;
		canHide: boolean;
		/** Sticks at this left offset (px) when the table scrolls sideways (the Name column). */
		sticky?: number | null;
		/** `dir` null: the click's own cycle (up, down, off). */
		onsort: (dir: 'asc' | 'desc' | null | 'cycle') => void;
		onfilter: () => void;
		onhide: () => void;
		/** `final` false while dragging. */
		onresize: (width: number, final: boolean) => void;
		/** Another heading (its id) was dropped on this one. */
		onreorder: (fromId: string) => void;
	} = $props();

	const ariaSort = $derived(sortEnabled && column.sortable ? (sort?.column === column.id ? (sort.dir === 'asc' ? 'ascending' : 'descending') : 'none') : undefined);
	const dir = $derived(sort?.column === column.id ? sort.dir : null);
	let dragOver = $state(false);

	function down(e: PointerEvent) {
		e.preventDefault();
		const startX = e.clientX;
		const start = base;
		const move = (m: PointerEvent) => onresize(clampWidth(start + m.clientX - startX, column.minWidth), false);
		const up = (m: PointerEvent) => {
			window.removeEventListener('pointermove', move);
			window.removeEventListener('pointerup', up);
			onresize(clampWidth(start + m.clientX - startX, column.minWidth), true);
		};
		window.addEventListener('pointermove', move);
		window.addEventListener('pointerup', up);
	}

	function key(e: KeyboardEvent) {
		const d = resizeKey(e);
		if (!d) return;
		e.preventDefault();
		onresize(stepWidth(base, d, column.minWidth, e.shiftKey), true);
	}
</script>

<!-- Dragging a heading is the pointer's way to reorder; the keyboard's is the Columns list. -->
<!-- svelte-ignore a11y_interactive_supports_focus -->
<div
	class="head"
	class:over={dragOver}
	class:sticky={sticky !== null}
	style:left={sticky !== null ? `${sticky}px` : undefined}
	role="columnheader"
	aria-sort={ariaSort}
	data-col={column.id}
	draggable={!column.alwaysShown}
	ondragstart={(e) => e.dataTransfer?.setData('text/plain', column.id)}
	ondragover={(e) => {
		e.preventDefault();
		dragOver = true;
	}}
	ondragleave={() => (dragOver = false)}
	ondrop={(e) => {
		e.preventDefault();
		dragOver = false;
		const from = e.dataTransfer?.getData('text/plain');
		if (from && from !== column.id) onreorder(from);
	}}
>
	{#if sortEnabled && column.sortable}
		<button type="button" class="label" class:end={column.align === 'end'} tabindex={-1} data-head-key onclick={() => onsort('cycle')} data-testid={`sort-${column.id}`}>
			<span class="text">{column.label}</span>
			{#if dir}<Icon path={dir === 'asc' ? CHEVRON_UP : CHEVRON_DOWN} size={16} />{/if}
			<span class="sr-only">{dir === 'asc' ? ', sorted up' : dir === 'desc' ? ', sorted down' : ', not sorted. Press to sort'}</span>
		</button>
	{:else}
		<span class="label plain" class:end={column.align === 'end'}><span class="text">{column.label}</span></span>
	{/if}
	<ColumnMenu
		{column}
		{sort}
		{sortEnabled}
		{canHide}
		onsort={(d) => onsort(d)}
		{onfilter}
		{onhide}
		onwider={() => onresize(stepWidth(base, 1, column.minWidth), true)}
		onnarrower={() => onresize(stepWidth(base, -1, column.minWidth), true)}
	/>
	<!-- A focusable splitter: arrows resize it (the menu's Wider and Narrower do the same). -->
	<!-- svelte-ignore a11y_no_noninteractive_element_interactions, a11y_no_noninteractive_tabindex -->
	<div
		class="grip"
		role="separator"
		aria-orientation="vertical"
		aria-label={`Resize ${column.label}`}
		aria-valuenow={base}
		aria-valuemin={column.minWidth}
		aria-valuemax={MAX_WIDTH}
		tabindex="-1"
		onpointerdown={down}
		onkeydown={key}
		data-testid={`grip-${column.id}`}
	></div>
</div>

<style>
	.head {
		position: relative;
		display: flex;
		align-items: center;
		gap: var(--space-1);
		min-width: 0;
		padding-inline: var(--space-3) 24px;
		background: var(--bg);
		border-bottom: 1px solid var(--border);
		color: var(--text-2);
		font: var(--t-label);
	}
	.head.sticky {
		position: sticky;
		z-index: 3;
	}
	.head.over {
		outline: 2px solid var(--focus);
		outline-offset: -2px;
	}
	.label {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		flex: 1;
		min-width: 0;
		min-height: var(--hit);
		padding: 0;
		border: 0;
		background: transparent;
		color: inherit;
		font: inherit;
		text-align: start;
		cursor: pointer;
	}
	.label.plain {
		cursor: default;
	}
	.label.end {
		justify-content: flex-end;
	}
	.label:hover:not(.plain) {
		color: var(--text-strong);
	}
	.text {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.grip {
		position: absolute;
		inset-block: 0;
		inset-inline-end: 0;
		width: 24px;
		cursor: col-resize;
		touch-action: none;
	}
	.grip::after {
		content: '';
		position: absolute;
		inset-block: 10px;
		inset-inline-end: 10px;
		width: 2px;
		background: var(--control-line);
		opacity: 0.5;
	}
	.grip:hover::after,
	.grip:focus-visible::after {
		opacity: 1;
		background: var(--text-strong);
	}
</style>
