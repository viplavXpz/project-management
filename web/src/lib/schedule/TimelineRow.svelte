<script lang="ts">
	/**
	 * One timeline row (a person or a project): a `role="group"` named after it, a sticky header,
	 * the double-booked bands with their text, the ◆ client dates and the bars in view (D12: only
	 * bars overlapping the rendered days, plus the focused bar).
	 */
	import type { Snippet } from 'svelte';
	import Bar from './Bar.svelte';
	import BarTooltip from './BarTooltip.svelte';
	import { dayNumber, formatRange } from './dates';
	import { LANE_HEIGHT, ROW_PADDING, type BarModel, type RowModel } from './layout';
	import { clipToDays } from './virtual';
	import { draggedDates } from './drag';
	import type { DragController } from './drag.svelte';

	let {
		row,
		index,
		top,
		width,
		canvasStartN,
		fromN,
		toN,
		viewLeftN,
		dayWidth,
		nameWidth,
		focusKey,
		header,
		onopen,
		onclash,
		onfocusbar,
		drag,
		saving = null
	}: {
		row: RowModel;
		index: number;
		top: number;
		width: number;
		canvasStartN: number;
		/** The rendered days, as day numbers. */
		fromN: number;
		toN: number;
		/** The first day in view (day number): a bar starting before it keeps its name in view. */
		viewLeftN: number;
		dayWidth: number;
		nameWidth: number;
		/** The bar key in the tab order when it is in this row, else null. */
		focusKey: string | null;
		header: Snippet;
		onopen: (bar: BarModel, el: HTMLElement) => void;
		/** The red stretch under a person's bars was pressed (person id, first day). */
		onclash?: (person: string, start: string) => void;
		onfocusbar: (bar: BarModel, row: number) => void;
		/** The page's drag controller (bars are dragged only when it is given). */
		drag?: DragController;
		/** The key of the bar being saved. */
		saving?: string | null;
	} = $props();

	const x = (n: number) => nameWidth + (n - canvasStartN) * dayWidth;

	const shown = $derived.by(() => {
		const out: { bar: BarModel; from: number; to: number }[] = [];
		for (const bar of row.bars) {
			// A bar being dragged is drawn on the days it would land on.
			const d = drag?.for(bar.key);
			if (d) {
				const to = draggedDates(d.mode, bar.start, bar.end, d.deltaDays);
				out.push({ bar, from: dayNumber(to.start), to: dayNumber(to.end) });
				continue;
			}
			const clip = clipToDays(bar.startN, bar.endN, fromN, toN);
			if (clip) out.push({ bar, ...clip });
			else if (bar.key === focusKey) out.push({ bar, from: bar.startN, to: bar.endN });
		}
		return out;
	});
	const bands = $derived(
		row.overbooked
			.map((o) => ({ ...o, s: dayNumber(o.start), e: dayNumber(o.end) }))
			.filter((o) => clipToDays(o.s, o.e, fromN, toN))
	);
	// Busy on a project this viewer cannot see: drawn behind the bars, days only.
	const elsewhere = $derived(
		(row.busy ?? [])
			.map((o) => ({ ...o, s: dayNumber(o.start), e: dayNumber(o.end) }))
			.filter((o) => clipToDays(o.s, o.e, fromN, toN))
	);
	const diamonds = $derived(
		shown.filter(({ bar }) => bar.agreedDate && bar.kind !== 'task' && dayNumber(bar.agreedDate) >= fromN && dayNumber(bar.agreedDate) <= toN)
	);
</script>

<div
	class="row"
	role="group"
	aria-label={row.label}
	data-row={index}
	data-row-id={row.key}
	class:drop={drag?.target?.kind === 'row' && drag.target.id === row.key}
	style="top:{top}px;height:{row.height}px;width:{width}px"
>
	<div class="head" data-row-head style="width:{nameWidth}px">
		{@render header()}
	</div>
	{#if elsewhere.length > 0}
		<span class="sr-only">Busy on other projects: {elsewhere.map((o) => formatRange(o.start, o.end)).join(', ')}</span>
	{/if}
	{#each elsewhere as o (o.start)}
		<div class="busy" style="left:{x(o.s)}px;width:{(o.e - o.s + 1) * dayWidth}px" data-busy={o.start} aria-hidden="true">
			{#if (o.e - o.s + 1) * dayWidth >= 120}<span>Busy elsewhere</span>{/if}
		</div>
	{/each}
	{#each bands as o (o.start)}
		<div
			class="double"
			style="left:{x(o.s)}px;width:{(o.e - o.s + 1) * dayWidth}px"
			data-double-booked={o.start}
		>
			{#if onclash && row.kind === 'person'}
				<button type="button" class="double-text hit" onclick={() => onclash(row.id, o.start)} aria-label={`Double-booked ${formatRange(o.start, o.end)}: reassign one to someone free`}>
					{(o.e - o.s + 1) * dayWidth >= 84 ? 'Double-booked' : ''}{(o.e - o.s + 1) * dayWidth >= 170 ? ` ${formatRange(o.start, o.end)}` : ''}
				</button>
			{:else if (o.e - o.s + 1) * dayWidth >= 84}
				<span class="double-text">Double-booked{(o.e - o.s + 1) * dayWidth >= 170 ? ` ${formatRange(o.start, o.end)}` : ''}</span>
			{/if}
		</div>
	{/each}
	{#each diamonds as { bar } (bar.key)}
		<BarTooltip date={bar.agreedDate!} how={bar.agreedHow} left={x(dayNumber(bar.agreedDate!) + 1) - 1} />
	{/each}
	{#each shown as { bar, from, to } (bar.key)}
		<Bar
			byPerson={row.kind === 'person'}
			{bar}
			left={x(from) + 1}
			width={Math.max(4, (to - from + 1) * dayWidth - 2)}
			top={ROW_PADDING / 2 + bar.lane * LANE_HEIGHT + 2}
			focusable={bar.key === focusKey}
			labelMax={from < viewLeftN ? (to - viewLeftN + 1) * dayWidth - 8 : undefined}
			clippedStart={from > bar.startN && !drag?.for(bar.key)}
			clippedEnd={to < bar.endN && !drag?.for(bar.key)}
			{onopen}
			onpress={drag
				? (e, b, mode) => drag.press(e, b, mode, row.kind === 'person' ? row.key : null)
				: undefined}
			drag={drag?.for(bar.key) ?? null}
			saving={saving === bar.key}
			dy={drag?.for(bar.key) ? drag.dy : 0}
			onfocusbar={(b) => onfocusbar(b, index)}
		/>
	{/each}
</div>

<style>
	.row {
		position: absolute;
		left: 0;
		border-bottom: 1px solid var(--border);
	}
	.row.drop {
		outline: 2px solid var(--focus);
		outline-offset: -2px;
		background: rgba(110, 168, 254, 0.08);
	}
	.head {
		position: sticky;
		left: 0;
		z-index: 4;
		height: 100%;
		padding: 4px var(--space-2);
		background: var(--surface-1);
		border-right: 1px solid var(--border);
		overflow: hidden;
		font-size: 13px;
	}
	/* Another project, not shown to this viewer: a quiet hatch behind the bars, never over them. */
	.busy {
		position: absolute;
		top: 2px;
		bottom: 2px;
		border-radius: 4px;
		background: repeating-linear-gradient(135deg, var(--surface-3) 0 6px, transparent 6px 12px);
		pointer-events: none;
	}
	.busy span {
		position: absolute;
		left: 6px;
		bottom: 2px;
		font-size: 12px;
		color: var(--text-2);
		white-space: nowrap;
	}
	.double {
		position: absolute;
		top: 0;
		bottom: 0;
		border: 2px solid var(--danger);
		background: repeating-linear-gradient(
			135deg,
			rgba(248, 112, 117, 0.16) 0 6px,
			rgba(248, 112, 117, 0.04) 6px 12px
		);
		pointer-events: none;
	}
	/* In the strip under the bars (the row is taller by DOUBLE_STRIP), so it never overprints one. */
	.double-text.hit {
		pointer-events: auto;
		cursor: pointer;
		right: 0;
		max-width: none;
		border: 0;
		min-width: 16px;
		height: 16px;
		text-align: left;
		overflow: visible;
	}
	/* A 24 px target around the 16 px strip, in the free space above and below it. */
	.double-text.hit::after {
		content: '';
		position: absolute;
		inset: -4px 0;
	}
	.double-text {
		position: absolute;
		left: 2px;
		bottom: 0;
		max-width: calc(100% - 4px);
		overflow: hidden;
		padding: 0 4px;
		line-height: 12px;
		background: var(--bg);
		color: var(--danger);
		font-size: 12px;
		font-weight: 700;
		white-space: nowrap;
	}
</style>
