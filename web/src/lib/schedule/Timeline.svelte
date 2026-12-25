<script lang="ts">
	/**
	 * The windowed, virtualised timeline (Plan 5 D12, D14). The canvas spans a fixed run of days
	 * around the starting day; the data is whatever window the page has fetched. Only the rows in
	 * view (plus 6 of overscan, and the focused row) and only the days in view are drawn, and at
	 * most MAX_DOM_BARS bars.
	 *
	 * Keyboard (roving focus): Tab enters at one bar; ←/→ the previous or next bar in the row;
	 * ↑/↓ the nearest bar in the row above or below; Home/End the first or last bar of the row
	 * (Ctrl+Home/End of the timeline); Enter, Space or a click opens the bar's details.
	 */
	import { tick } from 'svelte';
	import HealthBadge from '$lib/components/HealthBadge.svelte';
	import TurnBadge from '$lib/components/TurnBadge.svelte';
	import DayHeader from './DayHeader.svelte';
	import TimelineRow from './TimelineRow.svelte';
	import { dayFromNumber, dayNumber, formatDay, isWorking } from './dates';
	import type { DragController } from './drag.svelte';
	import type { BarModel, RowModel } from './layout';
	import { DAY_WIDTH, type ProjectInfo, type ScheduleView, type Zoom } from './types';
	import { prefixOffsets, visibleDays, visibleRows } from './virtual';

	let {
		data,
		rows,
		zoom,
		canvasStartN,
		canvasDays,
		startN,
		projectInfo,
		names,
		onvisible,
		onfirstday,
		onopen,
		onclash,
		drag,
		saving = null
	}: {
		data: ScheduleView;
		rows: RowModel[];
		zoom: Zoom;
		canvasStartN: number;
		canvasDays: number;
		/** The day number to show first. */
		startN: number;
		projectInfo: ReadonlyMap<string, ProjectInfo>;
		names: ReadonlyMap<string, string>;
		/** The days in view changed (day numbers). */
		onvisible: (first: number, last: number) => void;
		/** The first day in view changed (for the address bar). */
		onfirstday?: (day: string) => void;
		/** A bar was activated (click, Enter, Space): the page opens its Change dialog. */
		onopen: (bar: BarModel, el: HTMLElement) => void;
		/** A red double-booked stretch was pressed: the person's id and the stretch's first day. */
		onclash?: (person: string, start: string) => void;
		/** Drags bars with the pointer (fine pointers only; others use the dialog). */
		drag?: DragController;
		/** The key of the bar being saved. */
		saving?: string | null;
	} = $props();

	/** Hard cap on bar elements in the DOM at any zoom (budget). */
	const MAX_DOM_BARS = 1500;
	const NAME_W = 200;
	const HEADER_H = 48;
	/** A strip under the last row: room to let go "below the rows" (which cancels a drag, QA-1) now
	 *  that the board ends on its last row with work (round 3, ui 10). */
	const FOOT_H = 12;

	let scroller: HTMLDivElement | undefined = $state();
	let scrollLeft = $state(0);
	let scrollTop = $state(0);
	let vw = $state(0);
	let vh = $state(0);
	let outerH = $state(0);
	let winH = $state(0);

	const dw = $derived(DAY_WIDTH[zoom]);
	const totalW = $derived(NAME_W + canvasDays * dw);
	const offsets = $derived(prefixOffsets(rows.map((r) => r.height)));
	const totalH = $derived(offsets[offsets.length - 1] ?? 0);
	/** The board ends on a whole row: as tall as the window allows (as the CSS rule below), cut back
	 *  to the last row that fits, so no lane is sliced by its foot (UI audit 23 Dec, 46). */
	const fitHeight = $derived.by(() => {
		if (!winH || !outerH) return null;
		const edges = Math.max(0, outerH - vh);
		const room = Math.max(360, winH - 300) - edges;
		if (HEADER_H + totalH + FOOT_H <= room) return null;
		let best = 0;
		for (const o of offsets) {
			if (HEADER_H + o > room) break;
			best = o;
		}
		return best > 0 ? HEADER_H + best + edges : null;
	});
	/** Rows hidden below the board's foot, and the height of its own horizontal scrollbar. */
	const moreBelow = $derived(vh > 0 && HEADER_H + totalH + FOOT_H - (scrollTop + vh) > FOOT_H + 1);
	const scrollbarH = $derived(Math.max(0, outerH - vh - 2));
	const todayN = $derived(dayNumber(data.today));
	const holidays = $derived(new Map(data.holidays.map((h) => [h.date, h.name])));
	const holidayDays = $derived(data.holidays.map((h) => h.date));

	// Days in view (indexes from the canvas start), and the days bars are drawn for: a quarter
	// width more on each side so short scrolls do not pop bars in.
	const days = $derived(visibleDays(Math.max(0, scrollLeft), Math.max(1, vw - NAME_W), dw, canvasDays));
	const margin = $derived(Math.ceil((days.last - days.first + 1) / 4));
	const fromN = $derived(canvasStartN + Math.max(0, days.first - margin));
	const toN = $derived(canvasStartN + Math.min(canvasDays - 1, days.last + margin));

	// Roving focus: the bar in the tab order (row index and bar key).
	let focusRow = $state<number | null>(null);
	let focusKey = $state<string | null>(null);

	// The first paint of the rows is split in two tasks: the first rows at once, the rest on the
	// next turn (a big window's whole viewport of bars in one task was over 200 ms).
	const FIRST_ROWS = 7;
	let rowCap = $state(FIRST_ROWS);
	$effect(() => {
		if (vw === 0 || rowCap === Infinity) return;
		const t = setTimeout(() => (rowCap = Infinity), 0);
		return () => clearTimeout(t);
	});

	const rendered = $derived.by(() => {
		if (vw === 0 && typeof window !== 'undefined') return [] as number[];
		return capRows(wanted(), rowCap, focusRow);
	});

	function capRows(idx: number[], cap: number, keep: number | null): number[] {
		if (idx.length <= cap) return idx;
		const out = idx.slice(0, cap);
		if (keep != null && idx.includes(keep) && !out.includes(keep)) out.push(keep);
		return out;
	}

	function wanted(): number[] {
		const viewport = Math.max(0, (vh || 600) - HEADER_H);
		for (const overscan of [6, 2, 0]) {
			const idx = visibleRows(offsets, scrollTop, viewport, overscan, focusRow);
			let count = 0;
			for (const i of idx) for (const b of rows[i].bars) if (b.endN >= fromN && b.startN <= toN) count++;
			if (count <= MAX_DOM_BARS || overscan === 0) return idx;
		}
		return [] as number[];
	}

	// With nothing focused yet, Tab enters at the first bar in view.
	const entry = $derived.by(() => {
		if (focusKey !== null && focusRow !== null && rows[focusRow]?.bars.some((b) => b.key === focusKey)) {
			return { row: focusRow, key: focusKey };
		}
		for (const i of rendered) {
			const first = [...rows[i].bars]
				.filter((b) => b.endN >= fromN && b.startN <= toN)
				.sort((a, b) => a.startN - b.startN || a.lane - b.lane)[0];
			if (first) return { row: i, key: first.key };
		}
		return null;
	});

	// Scroll to the first day once, and keep the first day in view when the zoom changes.
	let anchorN = $state<number | null>(null);
	let lastZoom: Zoom | null = null;
	$effect(() => {
		if (!scroller) return;
		const z = zoom;
		const target = lastZoom === null ? startN : (anchorN ?? startN);
		if (lastZoom !== z) {
			lastZoom = z;
			scroller.scrollLeft = Math.max(0, (target - canvasStartN) * DAY_WIDTH[z]);
			scrollLeft = scroller.scrollLeft;
		}
	});

	$effect(() => {
		if (vw === 0) return;
		const first = canvasStartN + days.first;
		const last = canvasStartN + days.last;
		onvisible(first, last);
		onfirstday?.(dayFromNumber(first));
	});

	/** Scroll so `n` (a day number) is in view, a third of the way in. */
	export function scrollToDay(n: number) {
		if (!scroller) return;
		scroller.scrollLeft = Math.max(0, (n - canvasStartN) * dw - (vw - NAME_W) / 3);
		onscroll();
	}

	function onscroll() {
		if (!scroller) return;
		scrollLeft = scroller.scrollLeft;
		scrollTop = scroller.scrollTop;
		anchorN = canvasStartN + Math.floor(scrollLeft / dw);
	}

	/** Scroll so the bar and its row are in view. */
	function reveal(rowIndex: number, bar: BarModel) {
		if (!scroller) return;
		const left = (bar.startN - canvasStartN) * dw;
		const right = (bar.endN - canvasStartN + 1) * dw;
		const viewW = vw - NAME_W;
		if (left < scroller.scrollLeft || right > scroller.scrollLeft + viewW) {
			scroller.scrollLeft = Math.max(0, right - left > viewW ? left : left - Math.max(0, (viewW - (right - left)) / 2));
		}
		const top = offsets[rowIndex];
		const bottom = offsets[rowIndex + 1];
		const viewH = vh - HEADER_H;
		if (top < scroller.scrollTop) scroller.scrollTop = top;
		else if (bottom > scroller.scrollTop + viewH) scroller.scrollTop = bottom - viewH;
		onscroll();
	}

	async function moveTo(rowIndex: number, bar: BarModel) {
		focusRow = rowIndex;
		focusKey = bar.key;
		reveal(rowIndex, bar);
		await tick();
		scroller
			?.querySelector<HTMLElement>(`[data-row="${rowIndex}"] [data-key="${CSS.escape(bar.key)}"]`)
			?.focus();
	}

	function sorted(row: RowModel): BarModel[] {
		return [...row.bars].sort((a, b) => a.startN - b.startN || a.lane - b.lane);
	}

	function nearest(list: BarModel[], to: BarModel): BarModel {
		let best = list[0];
		let score = Infinity;
		for (const b of list) {
			const overlap = b.startN <= to.endN && to.startN <= b.endN;
			const s = overlap ? Math.abs(b.startN - to.startN) / 1000 : Math.abs(b.startN - to.startN);
			if (s < score) {
				score = s;
				best = b;
			}
		}
		return best;
	}

	function onkeydown(e: KeyboardEvent) {
		const target = e.target as HTMLElement;
		if (!target.matches('[data-bar]')) return;
		const rowIndex = Number(target.closest<HTMLElement>('[data-row]')?.dataset.row);
		const row = rows[rowIndex];
		if (!row) return;
		const list = sorted(row);
		const at = list.findIndex((b) => b.key === target.dataset.key);
		const current = list[at];
		if (!current) return;
		let next: { row: number; bar: BarModel } | null = null;
		switch (e.key) {
			case 'ArrowRight':
				if (at + 1 < list.length) next = { row: rowIndex, bar: list[at + 1] };
				break;
			case 'ArrowLeft':
				if (at > 0) next = { row: rowIndex, bar: list[at - 1] };
				break;
			case 'ArrowDown':
			case 'ArrowUp': {
				const step = e.key === 'ArrowDown' ? 1 : -1;
				for (let i = rowIndex + step; i >= 0 && i < rows.length; i += step) {
					if (rows[i].bars.length) {
						next = { row: i, bar: nearest(rows[i].bars, current) };
						break;
					}
				}
				break;
			}
			case 'Home':
			case 'End': {
				if (e.ctrlKey || e.metaKey) {
					const order = e.key === 'Home' ? rows.map((_, i) => i) : rows.map((_, i) => rows.length - 1 - i);
					for (const i of order) {
						const s = sorted(rows[i]);
						if (s.length) {
							next = { row: i, bar: e.key === 'Home' ? s[0] : s[s.length - 1] };
							break;
						}
					}
				} else {
					next = { row: rowIndex, bar: e.key === 'Home' ? list[0] : list[list.length - 1] };
				}
				break;
			}
			default:
				return;
		}
		e.preventDefault();
		if (next) void moveTo(next.row, next.bar);
	}

	function open(bar: BarModel, el: HTMLElement) {
		// The click that ends a drag opens nothing.
		if (drag?.suppressClick) return;
		onopen(bar, el);
	}

	function rowHeaderInfo(row: RowModel) {
		return row.kind === 'project' ? projectInfo.get(row.id) : undefined;
	}

	const nonWorking = $derived.by(() => {
		const out: { i: number; day: string; holiday: boolean }[] = [];
		for (let i = days.first; i <= days.last; i++) {
			const day = dayFromNumber(canvasStartN + i);
			if (!isWorking(day, data.weekdays, holidayDays)) out.push({ i, day, holiday: holidays.has(day) });
		}
		return out;
	});
</script>

<svelte:window bind:innerHeight={winH} />
<div class="wrap">
<div
	class="scroller"
	bind:this={scroller}
	bind:clientWidth={vw}
	bind:clientHeight={vh}
	bind:offsetHeight={outerH}
	{onscroll}
	data-timeline
	data-zoom={zoom}
	style="--name-w:{NAME_W}px;--header-h:{HEADER_H}px"
	style:max-height={fitHeight ? `${fitHeight}px` : undefined}
>
	<div class="canvas" style="width:{totalW}px;height:{HEADER_H + totalH + FOOT_H}px">
		<div class="header" data-timeline-header style="width:{totalW}px;height:{HEADER_H}px">
			<div class="corner" style="width:{NAME_W}px">
				<span class="muted">Dates are IST</span>
			</div>
			<DayHeader
				{canvasStartN}
				first={days.first}
				last={days.last}
				dayWidth={dw}
				nameWidth={NAME_W}
				weekdays={data.weekdays}
				{holidays}
				{todayN}
			/>
		</div>
		<div class="body" style="height:{totalH}px" role="presentation" {onkeydown}>
			{#each nonWorking as d (d.i)}
				<div
					class="shade"
					class:holiday={d.holiday}
					data-shade={d.day}
					style="left:{NAME_W + d.i * dw}px;width:{dw}px"
				></div>
			{/each}
			{#if todayN >= canvasStartN && todayN < canvasStartN + canvasDays}
				<div class="today" style="left:{NAME_W + (todayN - canvasStartN) * dw + dw / 2}px" data-today-line></div>
			{/if}
			{#each rendered as i (rows[i].key)}
				{@const row = rows[i]}
				<TimelineRow
					{row}
					index={i}
					top={offsets[i]}
					width={totalW}
					{canvasStartN}
					{fromN}
					{toN}
					viewLeftN={canvasStartN + days.first}
					dayWidth={dw}
					nameWidth={NAME_W}
					focusKey={entry?.row === i ? entry.key : null}
					onopen={open}
					{onclash}
					{drag}
					{saving}
					onfocusbar={(bar, r) => {
						focusRow = r;
						focusKey = bar.key;
					}}
				>
					{#snippet header()}
						<div class="row-name" title={row.label}>{row.label}</div>
						{#if row.kind === 'person'}
							{#if row.isFreelancer}
								<div class="row-note muted">
									Freelancer{row.accessEndsOn ? ` until ${formatDay(row.accessEndsOn)}` : ''}
								</div>
							{/if}
							{#if row.pastAccess}
								<div class="row-note warn" data-testid="past-access">
									{row.pastAccess} {row.pastAccess === 1 ? 'milestone or task runs' : 'milestones or tasks run'} past that day
								</div>
							{/if}
							{#if row.overbooked.length}
								<div class="row-note warn">
									{row.overbooked.length} double-booked {row.overbooked.length === 1 ? 'stretch' : 'stretches'}
								</div>
							{/if}
						{:else}
							{@const info = rowHeaderInfo(row)}
							{#if info}
								<div class="row-badges"><HealthBadge health={info.health} /> <TurnBadge turn={info.turn} /></div>
							{/if}
						{/if}
					{/snippet}
				</TimelineRow>
			{/each}
			{#if rows.length === 0}
				<p class="empty muted" style="left:{NAME_W + 16}px">Nothing planned in these dates.</p>
			{/if}
		</div>
	</div>
</div>
<!-- More rows below the board's foot: the standard fade says so (round 3, ui 10), drawn over the
     rows only, never over the scrollbar under them. -->
{#if moreBelow}<div class="fade" aria-hidden="true" style:bottom="{scrollbarH + 1}px" data-testid="timeline-more-below"></div>{/if}
</div>

<style>
	.scroller {
		position: relative;
		width: 100%;
		/* As tall as its rows, at most the window (polish 9). */
		max-height: max(360px, calc(100vh - 300px));
		overflow: auto;
		/* The row names and the day header stick; what is scrolled or focused into view stops short of them. */
		scroll-padding-left: var(--name-w);
		scroll-padding-top: var(--header-h);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		background: var(--bg);
		overscroll-behavior: contain;
	}
	.wrap {
		position: relative;
	}
	.fade {
		position: absolute;
		left: 1px;
		right: 1px;
		height: 36px;
		z-index: 8;
		background: linear-gradient(to bottom, transparent, var(--bg));
		border-radius: 0 0 var(--radius-input) var(--radius-input);
		pointer-events: none;
	}
	.canvas {
		position: relative;
	}
	.header {
		position: sticky;
		top: 0;
		z-index: 6;
		background: var(--surface-1);
		border-bottom: 1px solid var(--border);
	}
	.corner {
		position: sticky;
		left: 0;
		float: left;
		height: 100%;
		z-index: 7;
		padding: var(--space-2);
		background: var(--surface-1);
		border-right: 1px solid var(--border);
		font-size: 12px;
	}
	.body {
		position: relative;
	}
	.shade {
		position: absolute;
		top: 0;
		bottom: 0;
		background: rgba(255, 255, 255, 0.035);
		pointer-events: none;
	}
	.shade.holiday {
		background: repeating-linear-gradient(135deg, rgba(242, 184, 75, 0.08) 0 4px, transparent 4px 8px);
	}
	.today {
		position: absolute;
		top: 0;
		bottom: 0;
		width: 0;
		border-left: 2px solid var(--text-strong);
		z-index: 3;
		pointer-events: none;
	}
	.row-name {
		color: var(--text-strong);
		font-weight: 600;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.row-note {
		font-size: 12px;
		white-space: nowrap;
	}
	.row-note.warn {
		color: var(--danger);
		font-weight: 600;
		/* "1 milestone or task runs past that day" takes two lines; the row is sized for them. */
		white-space: normal;
		line-height: 18px;
	}
	.row-badges {
		display: flex;
		gap: var(--space-2);
		flex-wrap: wrap;
		font-size: 12px;
	}
	.empty {
		position: absolute;
		top: var(--space-4);
	}
	@media (prefers-reduced-motion: reduce) {
		.scroller {
			scroll-behavior: auto;
		}
	}
</style>
