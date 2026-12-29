<script lang="ts" module>
	import {
		columnFilteringFeature,
		columnOrderingFeature,
		columnSizingFeature,
		columnVisibilityFeature,
		rowSortingFeature,
		tableFeatures
	} from '@tanstack/svelte-table';

	/** TanStack Table keeps the columns' state (shown, order, widths, sort, filters); the server
	 *  does the sorting and filtering, so both are manual and no row model is registered. */
	const features = tableFeatures({
		columnVisibilityFeature,
		columnOrderingFeature,
		columnSizingFeature,
		rowSortingFeature,
		columnFilteringFeature
	});

	/** A change of a cell, handed to the page to send. `undo` is true when it puts a value back. */
	export interface CellChange<Row> {
		row: Row;
		column: import('./columns').ColumnDef<Row>;
		value: unknown;
		undo: boolean;
	}
</script>

<script lang="ts" generics="Row extends { id: string }">
	/**
	 * DataTable: a server-driven table. Rows come from a `Rows` store (pages of 100 as the person
	 * scrolls), the sort and filters from the `view`; every change goes up through `onviewchange`
	 * and the page decides what to read. Only the rows on screen exist (TanStack Virtual, 44 px
	 * each, less on a short window: `--table-row` in tokens.css); the heading row and the Name column
	 * stay in view; under 768 px each row is the page's
	 * `phoneRow` and there is no grid.
	 *
	 * Keyboard: Tab enters the grid at one cell (the rest are not tab stops); arrows move, Enter, F2,
	 * a double click or typing edits, Space ticks the row, Ctrl+Enter opens it. On a cell that cannot
	 * be edited Enter opens the lead too (the same on every table; said in the grid's description).
	 *
	 * Screen readers: `role="grid"`, `aria-rowcount`, `aria-rowindex`, `aria-colcount`, `aria-sort`;
	 * the count and "N filters on" are announced (FilterBar); a saved or refused cell is toasted.
	 */
	import { createTable } from '@tanstack/svelte-table';
	import { createVirtualizer, defaultRangeExtractor } from '@tanstack/svelte-virtual';
	import { get } from 'svelte/store';
	import { tick, untrack, type Snippet } from 'svelte';
	import { goto, snapshot } from '$app/navigation';
	import EmptyState from '../EmptyState.svelte';
	import Popover from '../Popover.svelte';
	import {
		DEFAULT_ROW_HEIGHT as ROW,
		MAX_WIDTH,
		TICK_WIDTH,
		type ColumnDef,
		before,
		byId,
		describeValue,
		dropOn,
		patchFor,
		shownIds,
		textOf,
		valueOf
	} from './columns';
	import CellEditor from './edit/CellEditor.svelte';
	import { CellSelection } from './edit/selection.svelte';
	import { Saves } from './edit/saves.svelte';
	import ColumnsPanel from './ColumnsPanel.svelte';
	import FilterBar from './FilterBar.svelte';
	import FilterEditor from './FilterEditor.svelte';
	import HeadCell from './HeadCell.svelte';
	import { fitWidths, headerMin } from './fit';
	import { gridKey, keysLine, keysShort } from './keys';
	import KeysHint from './KeysHint.svelte';
	import Menu from '../Menu.svelte';
	import { edgesY } from '../scroll-hint';
	import type { Rows } from './rows.svelte';
	import {
		type View,
		type ViewFilter,
		clearFilters,
		filterCount,
		hideColumn,
		nextSort,
		putFilter,
		removeFilter,
		reorder,
		resize,
		setSort,
		widthsOf
	} from './view';

	type Section = { key: string; label: string };
	type Item = { kind: 'section'; key: string; label: string } | { kind: 'row'; row: Row; index: number };

	let {
		columns: columnsIn,
		view,
		onviewchange,
		rows,
		label,
		noun = 'people',
		singular = noun,
		rowHref,
		selectable = true,
		selected = $bindable([]),
		allMatching = $bindable(false),
		sortable = true,
		editable = true,
		rowNoun = 'row',
		onedit,
		sectionOf,
		rowNote,
		rowHeld,
		viewbar,
		rowActions,
		actionsWidth = 0,
		rowHeight = ROW,
		phoneRow,
		toolbar,
		menu,
		phoneFilters,
		phoneFiltersOn = 0,
		emptyLine,
		filteredLine = 'Nothing matches these filters.',
		empty,
		contentMin
	}: {
		/** Every column this person may use (a rep's list has no Owner). */
		columns: ColumnDef<Row>[];
		/** The view being looked at: columns, widths, sort, filters. */
		view: View;
		onviewchange: (view: View) => void;
		rows: Rows<Row>;
		/** The grid's name for screen readers ("People"). */
		label: string;
		/** What the rows are called in counts ("people", "companies"). */
		noun?: string;
		/** One of them ("person"), for "1 person". */
		singular?: string;
		/** Where a row's name opens (the lead's page). */
		rowHref?: (row: Row) => string;
		selectable?: boolean;
		/** The ticked rows' ids. */
		selected?: string[];
		/** "Select all 312 matching": the ticks stand for every matching row. */
		allMatching?: boolean;
		/** The headings sort (Today does not). */
		sortable?: boolean;
		/** Cells may be edited at all (a preview edits nothing). */
		editable?: boolean;
		/** What a row is, for the keys line read to screen readers ("lead", "company"). */
		rowNoun?: string;
		/** Sends a saved cell; throws Error(sentence) when the server refuses; may return fields to put in the row (the new updated_at). */
		onedit?: (change: CellChange<Row>) => Promise<Partial<Row> | void>;
		/** Today: a heading row where the section changes. Rows must already come in section order. */
		sectionOf?: (row: Row) => Section | null;
		/** A few words beside the name ("updated"). */
		rowNote?: (row: Row) => string | null | undefined;
		/** A row held back for now: drawn muted and marked `data-held`. */
		rowHeld?: (row: Row) => boolean;
		/** At the right of the chips: "Save changes / Discard" of a changed view. Pass it only while the view is changed. */
		viewbar?: Snippet;
		/** The last cell of each row, outside the view (Today's Call button). Give its width. */
		rowActions?: Snippet<[Row]>;
		actionsWidth?: number;
		/** The height of a row (not of a heading or section row), when its cells say two lines
		 *  (Today's name with its reason under it); default 44 px. On a short window the tokens'
		 *  compact heights stand in for both. */
		rowHeight?: number;
		/** Under 768 px: the whole row. */
		phoneRow?: Snippet<[Row]>;
		/** The toolbar's first part: the search box, the view switcher. */
		toolbar?: Snippet;
		/** The toolbar's last part: the "..." menu. */
		menu?: Snippet;
		/** Under 768 px: the page's own filters, at the top of the Filters panel (Leads: "Booked by
		 *  me", round 3, ui no. 1: alone on a toolbar row of its own it cost a row of the list). */
		phoneFilters?: Snippet<[{ close: () => void }]>;
		/** How many of those are on, counted in the Filters button's badge under 768 px. */
		phoneFiltersOn?: number;
		/** Said when nothing matches and no filter is on. */
		emptyLine?: string;
		/** Said when nothing matches and a filter is on. */
		filteredLine?: string;
		/** The page's own empty state (an "Add person" button) when nothing is on and nothing is filtered. */
		empty?: Snippet;
		/** A column's least width for the rows loaded, when the page can say it (Leads: Status as
		 *  wide as the longest status on screen, round 4, ui no. 1); undefined for the others. It
		 *  stands in for the column's own `minWidth` while the table fits itself to its box, never
		 *  under its heading; a width a person set is kept. `measure` is the heading font's. */
		contentMin?: (columnId: string, rows: Row[], measure?: (text: string) => number) => number | undefined;
	} = $props();

	// ---- Columns, through TanStack Table -------------------------------------------------------
	// A heading never loses a word of its label: no column is narrower than its label on one line,
	// measured in the heading's own font once it has loaded (round 3, ui no. 4).
	let measure = $state<((text: string) => number) | undefined>();
	$effect(() => {
		if (!root || typeof document === 'undefined') return;
		const el = root;
		let gone = false;
		void (document.fonts?.ready ?? Promise.resolve()).then(() => {
			if (gone) return;
			const probe = document.createElement('span');
			probe.style.font = 'var(--t-label)';
			el.append(probe);
			const cs = getComputedStyle(probe);
			const font = `${cs.fontStyle} ${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`;
			probe.remove();
			const ctx = document.createElement('canvas').getContext('2d');
			if (!ctx || !cs.fontSize) return;
			ctx.font = font;
			const seen = new Map<string, number>();
			measure = (t) => {
				let w = seen.get(t);
				if (w === undefined) seen.set(t, (w = ctx.measureText(t).width));
				return w;
			};
		});
		return () => (gone = true);
	});
	// A finger has no hover (round 6, 8.7): a tight heading's menu shows only on hover or focus, so
	// on a touch tablet it could not be tapped. Without hover every heading's least width holds its
	// label and its menu side by side (and the sort arrow on the sorted one), so none is tight.
	let noHover = $state(false);
	$effect(() => {
		const mq = window.matchMedia('(hover: none)');
		noHover = mq.matches;
		const on = () => (noHover = mq.matches);
		mq.addEventListener('change', on);
		return () => mq.removeEventListener('change', on);
	});
	const MENU_ROOM = 32;
	const SORT_ROOM = 20;
	const headMin = (label: string, id: string) => headerMin(label, measure) + (noHover ? MENU_ROOM + (view.sort?.column === id ? SORT_ROOM : 0) : 0);
	const columns = $derived(columnsIn.map((c) => ({ ...c, minWidth: Math.max(c.minWidth, headMin(c.label, c.id)) })));
	let live = $state<Record<string, number>>({});
	const baseWidths = $derived(widthsOf(view, columns));
	const order = $derived(shownIds(columns, view.columns.map((c) => c.id)));
	const tanColumns = $derived(
		columns.map((c) => ({
			id: c.id,
			accessorFn: (r: Row) => valueOf(c, r),
			header: c.label,
			size: c.width,
			minSize: c.minWidth,
			maxSize: MAX_WIDTH,
			enableSorting: c.sortable,
			enableColumnFilter: c.filterable,
			enableHiding: !c.alwaysShown
		}))
	);

	const table = createTable({
		features,
		get columns() {
			return tanColumns;
		},
		get data() {
			return rows.items;
		},
		getRowId: (r: Row) => r.id,
		manualSorting: true,
		manualFiltering: true,
		state: {
			get columnVisibility() {
				const shown = new Set(order);
				return Object.fromEntries(columns.map((c) => [c.id, shown.has(c.id)]));
			},
			get columnOrder() {
				return order;
			},
			get columnSizing() {
				return Object.fromEntries(order.map((id) => [id, live[id] ?? baseWidths[id] ?? byId(columns, id)?.width ?? 160]));
			},
			get sorting() {
				return view.sort ? [{ id: view.sort.column, desc: view.sort.dir === 'desc' }] : [];
			},
			get columnFilters() {
				return view.filters.map((f) => ({ id: f.column, value: f }));
			}
		}
	} as never) as unknown as {
		getVisibleLeafColumns: () => { id: string; getSize: () => number; getIsSorted: () => false | 'asc' | 'desc' }[];
	};

	const leaf = $derived(table.getVisibleLeafColumns());
	const baseShown = $derived(leaf.map((l) => ({ def: byId(columns, l.id)!, width: l.getSize() })).filter((s) => s.def).map((s) => ({ ...s, width: Math.max(s.width, s.def.minWidth) })));
	// The table fills its box. Wider than the box: columns whose width the person did not set shrink
	// toward their minimum first (Name and Company last), and only then does it scroll sideways.
	// Narrower: the spare goes to Name and Company (Name counts double), else to the text columns,
	// else to the last column. A width the person set is kept.
	let boxW = $state(0);
	// The last column exists only for a page's own buttons (Today's Call): the name is the link, so no "Open" on every row.
	const hasAct = $derived(actionsWidth > 0);
	const fixedW = $derived((selectable ? TICK_WIDTH : 0) + (hasAct ? actionsWidth : 0));
	// A column every loaded row leaves empty ("–" all the way down) starts from its least width (its
	// heading on one line), so the room goes to what has words (UI round 2, no. 11: Job title, Next
	// action and Last note held only "–" at full width while Status, Company and Rep were cut).
	const emptyCol = (def: ColumnDef<Row>) => rows.items.length > 0 && rows.items.every((r) => /^[\s–—-]*$/.test(textOf(def, r) ?? ''));
	const shown = $derived.by(() => {
		const set = new Set([...view.columns.filter((c) => c.width !== undefined).map((c) => c.id), ...Object.keys(live)]);
		const widths = fitWidths(
			baseShown.map((s) => {
				// Empty and not sized by the person: its heading's least width. Sized by what is on
				// screen (the page says): that, never under its heading.
				const empty = !set.has(s.def.id) && !s.def.alwaysShown && emptyCol(s.def);
				const fits = set.has(s.def.id) || !contentMin || rows.items.length === 0 ? undefined : contentMin(s.def.id, rows.items, measure);
				const min =
					fits !== undefined
						? Math.max(fits, headMin(s.def.label, s.def.id))
						: empty
							? Math.min(s.def.minWidth, headMin(s.def.label, s.def.id))
							: s.def.minWidth;
				return { kind: s.def.kind, width: empty ? min : s.width, minWidth: min, set: set.has(s.def.id), grow: s.def.grow };
			}),
			boxW,
			fixedW
		);
		return baseShown.map((s, i) => ({ def: s.def, base: s.width, width: widths[i] }));
	});
	// One scroll: the grid runs from under the toolbar to the foot of the window at most (never under
	// five rows), so the page itself does not scroll on a table page. At most: a short list ends with
	// its last row, not an empty box (round 7, 6.7).
	let gridH = $state(520);
	// The rows' heights, as the tokens say them now (the virtualizer needs numbers): compact on a
	// short window. Read with the fit, which runs on every resize.
	let rowH = $state(untrack(() => rowHeight));
	let groupH = $state(ROW);
	let root = $state<HTMLElement>();
	function fit() {
		if (!scroller) return;
		const top = scroller.getBoundingClientRect().top + window.scrollY;
		// `--table-foot`: the page's own room under the grid (the layout gives a table page just that),
		// so the page itself never scrolls. What floats at the page's foot keeps its room under the
		// grid too (a call card), so the grid ends above it, never under it.
		const css = getComputedStyle(document.documentElement);
		const px = (name: string) => parseFloat(css.getPropertyValue(name)) || 0;
		rowH = (rowHeight > ROW ? px('--table-row-tall') : px('--table-row')) || rowHeight;
		groupH = px('--table-group') || ROW;
		// The "call not logged yet" banner too (`--wrapup-space`, round 4, ui no. 2).
		const foot = ['--needs-email-space', '--call-space', '--wrapup-space'].reduce((a, v) => a + px(v), 0);
		gridH = Math.max(6 * ROW, Math.floor(window.innerHeight - top - (px('--table-foot') || 16) - foot));
	}
	$effect(() => {
		void scroller;
		void view.filters.length;
		void phone;
		// (`fit` reads and writes the heights: untracked, so it never re-runs itself.)
		untrack(fit);
		if (!root) return;
		const ro = new ResizeObserver(fit);
		ro.observe(root);
		window.addEventListener('resize', fit);
		// A floating card at the foot writes its room on <html> as it comes, goes or grows.
		const foot = new MutationObserver(fit);
		foot.observe(document.documentElement, { attributes: true, attributeFilter: ['style'] });
		return () => {
			ro.disconnect();
			foot.disconnect();
			window.removeEventListener('resize', fit);
		};
	});
	const nameSticky = $derived(shown.length > 0 && !!shown[0].def.alwaysShown);
	const template = $derived(
		[selectable ? `${TICK_WIDTH}px` : '', ...shown.map((s) => `${s.width}px`), hasAct ? `${actionsWidth}px` : '']
			.filter(Boolean)
			.join(' ')
	);
	const totalWidth = $derived(fixedW + shown.reduce((a, s) => a + s.width, 0));
	const colCount = $derived(shown.length + (selectable ? 1 : 0) + (hasAct ? 1 : 0));
	const stickyLeft = $derived(selectable ? TICK_WIDTH : 0);

	// ---- Rows, sections, ticks -----------------------------------------------------------------
	const layout = $derived.by(() => {
		if (!sectionOf) return null;
		const items: Item[] = [];
		const at: number[] = [];
		let last: string | null = null;
		rows.items.forEach((row, index) => {
			const s = sectionOf(row);
			if (s && s.key !== last) (items.push({ kind: 'section', ...s }), (last = s.key));
			at[index] = items.length;
			items.push({ kind: 'row', row, index });
		});
		return { items, at };
	});
	const count = $derived(layout ? layout.items.length : rows.items.length);
	const itemAt = (i: number): Item | undefined => (layout ? layout.items[i] : rows.items[i] ? { kind: 'row', row: rows.items[i], index: i } : undefined);
	const flatOf = (rowIndex: number) => (layout ? (layout.at[rowIndex] ?? rowIndex) : rowIndex);
	const sectionRows = $derived(layout ? layout.items.length - rows.items.length : 0);
	const rowCount = $derived(rows.hasMore ? (rows.matching !== null ? rows.matching + sectionRows + 1 : -1) : count + 1);

	const picked = $derived(new Set(selected));
	const allLoaded = $derived(rows.items.length > 0 && rows.items.every((r) => picked.has(r.id)));
	const someLoaded = $derived(!allLoaded && rows.items.some((r) => picked.has(r.id)));

	function toggleRow(id: string) {
		selected = picked.has(id) ? selected.filter((x) => x !== id) : [...selected, id];
		allMatching = false;
	}
	function toggleAll(on: boolean) {
		selected = on ? rows.items.map((r) => r.id) : [];
		allMatching = false;
	}
	// A new query starts with nothing ticked.
	$effect(() => {
		void rows.query;
		untrack(() => {
			if (selected.length || allMatching) {
				selected = [];
				allMatching = false;
			}
		});
	});

	// ---- Phone ---------------------------------------------------------------------------------
	/** Under 1440 px there is no keys line (`KeysHint`): the headings carry it as a tooltip. */
	let small = $state(false);
	$effect(() => {
		const mq = window.matchMedia('(max-width: 1439.98px)');
		small = mq.matches;
		const on = () => (small = mq.matches);
		mq.addEventListener('change', on);
		return () => mq.removeEventListener('change', on);
	});
	let phone = $state(false);
	$effect(() => {
		const mq = window.matchMedia('(max-width: 767px)');
		phone = mq.matches;
		const on = () => (phone = mq.matches);
		mq.addEventListener('change', on);
		return () => mq.removeEventListener('change', on);
	});
	// A phone has no tick boxes until "Select" is pressed (UI audit, 23 Dec: a rep could not change
	// status, next action or list on a phone). Leaving it clears what was ticked.
	let picking = $state(false);
	$effect(() => {
		if (!phone || !selectable) untrack(() => (picking = false));
	});
	function pickMode(on: boolean) {
		picking = on;
		if (!on) {
			selected = [];
			allMatching = false;
		}
	}
	let sentinel = $state<HTMLElement>();
	$effect(() => {
		if (!phone || !sentinel) return;
		void rows.items.length; // a new observer after each page: it reports a sentinel that is still in view
		void rows.loading;
		const io = new IntersectionObserver((es) => es.some((e) => e.isIntersecting) && void rows.loadMore(), { rootMargin: '400px' });
		io.observe(sentinel);
		return () => io.disconnect();
	});

	/** Rows cut off below the box: its foot fades, the kit's cue for "more below" (round 7, 6.7: a
	 *  box ending on a whole row looked like the end of the list). */
	function moreBelow(node: HTMLElement) {
		const mark = () => node.toggleAttribute('data-more-bottom', edgesY(node).bottom);
		mark();
		node.addEventListener('scroll', mark, { passive: true });
		const sizes = new ResizeObserver(mark);
		sizes.observe(node);
		const body = node.querySelector('.body');
		if (body) sizes.observe(body);
		return {
			destroy() {
				node.removeEventListener('scroll', mark);
				sizes.disconnect();
			}
		};
	}
	// ---- Virtual rows --------------------------------------------------------------------------
	let scroller = $state<HTMLDivElement>();
	const keyAt = (i: number): string | number => {
		const it = itemAt(i);
		return it ? (it.kind === 'section' ? `s:${it.key}` : it.row.id) : i;
	};
	// Rows taller than their section rows: a new key function whenever the rows change, so the
	// virtualizer works the sizes out again (it keeps them while the count and the key function
	// stay, and a row may now stand where a section row stood).
	const keyFresh = $derived.by(() => {
		void layout;
		return (i: number) => keyAt(i);
	});
	const vopts = () => ({
		count,
		getScrollElement: () => scroller ?? null,
		estimateSize: (i: number) => (itemAt(i)?.kind === 'section' ? groupH : rowH),
		overscan: 8,
		scrollMargin: ROW,
		scrollPaddingStart: ROW,
		getItemKey: rowH === groupH ? keyAt : keyFresh,
		// The selected row is always drawn, so it keeps its place in the tab order and its focus.
		rangeExtractor: (range: Parameters<typeof defaultRangeExtractor>[0]) => {
			const base = defaultRangeExtractor(range);
			const a = sel.active ? flatOf(sel.active.row) : -1;
			return a >= 0 && a < count && !base.includes(a) ? [...base, a].sort((x, y) => x - y) : base;
		}
	});
	const virt = createVirtualizer<HTMLDivElement, HTMLDivElement>(vopts());
	// The store adapter does not track getter options: push the reactive ones.
	$effect(() => {
		void scroller;
		void sel.active?.row;
		get(virt).setOptions(vopts());
	});
	// New heights (the window crossed the compact line): the sizes kept are thrown away.
	$effect(() => {
		void rowH;
		void groupH;
		untrack(() => get(virt).measure());
	});
	$effect(() => {
		if (phone) return;
		void rows.loading;
		void rows.nextCursor;
		const items = $virt.getVirtualItems();
		const last = items[items.length - 1];
		if (last && last.index >= count - 30) untrack(() => void rows.loadMore());
	});

	// ---- Back keeps the place (review 5.1) -----------------------------------------------------
	// Leaving for a row and coming Back: as many rows as were loaded are read again, then the grid
	// (and on a phone the window) scrolls to where it was. Kept with the history entry.
	type Place = { top: number; y: number; n: number };
	let comeBack = $state<Place | null>(null);
	snapshot<Place>({
		id: `data-table:${untrack(() => label)}`,
		capture: () => ({ top: scroller?.scrollTop ?? 0, y: window.scrollY, n: rows.items.length }),
		restore: (v) => (comeBack = v && (v.top > 0 || v.y > 0) ? v : null)
	});
	$effect(() => {
		const want = comeBack;
		if (!want) return;
		if (rows.error) return void (comeBack = null);
		if (!rows.ready || rows.loading) return;
		if (rows.items.length < want.n && rows.hasMore) return void untrack(() => rows.loadMore());
		comeBack = null;
		void tick().then(() =>
			requestAnimationFrame(() => {
				if (scroller) scroller.scrollTop = want.top;
				if (want.y > 0) window.scrollTo(0, want.y);
			})
		);
	});

	// ---- Cells: selection, editing, saving -----------------------------------------------------
	const saves = new Saves();
	const keysId = $props.id();
	const sel = new CellSelection((cell) => canEdit(cell.row, cell.col));
	function canEdit(r: number, c: number): boolean {
		return editable && !!onedit && !!shown[c]?.def.editable && !!rows.items[r];
	}
	// Before the DOM updates, so an open editor never lands on another lead when rows shift.
	// Reads the rows and columns only: the selection it moves is written untracked, so selecting a
	// cell never re-runs this (a loop that once took the page down on any click).
	$effect.pre(() => {
		const ids = rows.items.map((r) => r.id);
		const n = shown.length;
		untrack(() => sel.setRows(ids, n));
	});

	async function focusActive() {
		await tick();
		for (let i = 0; i < 3; i++) {
			const a = sel.active;
			if (!a || !scroller) return;
			const el = scroller.querySelector<HTMLElement>(`[data-r="${a.row}"][data-c="${a.col}"]`);
			if (el) {
				el.focus({ preventScroll: false });
				return;
			}
			get(virt).scrollToIndex(flatOf(a.row), { align: 'auto' });
			await new Promise((res) => requestAnimationFrame(res));
		}
	}

	function onkeydown(e: KeyboardEvent) {
		if (sel.editing) {
			// A picker that closed gave the focus back to the cell itself: Escape there ends the edit.
			if (e.key === 'Escape' && (e.target as HTMLElement).getAttribute('role') === 'gridcell') {
				e.preventDefault();
				finishEdit('stay');
			}
			return;
		}
		const el = e.target as HTMLElement;
		if (el.getAttribute('role') !== 'gridcell' || el.dataset.r === undefined) return;
		if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') {
			e.preventDefault();
			openActive();
			return;
		}
		const plain = !e.ctrlKey && !e.metaKey && !e.altKey;
		// Review 13.1: the row's own button (Today's Call) is a key, not a Tab stop: Shift+Enter.
		if (plain && e.shiftKey && e.key === 'Enter' && hasAct) {
			const btn = el.closest('[role="row"]')?.querySelector<HTMLElement>('.act a[href], .act button:not([disabled])');
			if (btn) {
				e.preventDefault();
				btn.click();
			}
			return;
		}
		// Up from the first row reaches the column headings.
		if (plain && !e.shiftKey && e.key === 'ArrowUp' && el.dataset.r === '0') {
			const col = shown[Number(el.dataset.c)]?.def.id;
			const target = scroller?.querySelector<HTMLElement>(`.headrow [data-col="${col}"] [data-head-key]`);
			if (target) {
				e.preventDefault();
				target.focus();
			}
			return;
		}
		const action = gridKey(e, { editing: false, editable: sel.editable });
		if (!action) return;
		if (action.type === 'edit' && action.typed !== '' && shown[sel.active?.col ?? 0]?.def.kind === 'yes_no') return;
		const effect = sel.apply(action);
		if (!effect) return;
		e.preventDefault();
		if (effect.type === 'moved') void focusActive();
		else if (effect.type === 'tick' && sel.active) toggleRow(rows.items[sel.active.row].id);
		else if (effect.type === 'open') openActive();
	}

	// ---- The headings by keyboard (review 13.1) -------------------------------------------------
	// The grid is one Tab stop: the headings' controls are reached with Up from the first row, then
	// Left and Right move along them, Home and End go to the ends, Down goes back to the rows.
	function headKey(e: KeyboardEvent) {
		const list = Array.from(scroller?.querySelectorAll<HTMLElement>('.headrow [data-head-key]') ?? []);
		const at = e.target as HTMLElement;
		const i = list.indexOf(at);
		if (i < 0 || e.ctrlKey || e.metaKey || e.altKey) return;
		const go = (n: number) => {
			e.preventDefault();
			list[Math.max(0, Math.min(list.length - 1, n))]?.focus();
		};
		if (e.key === 'ArrowRight') return go(i + 1);
		if (e.key === 'ArrowLeft') return go(i - 1);
		if (e.key === 'Home') return go(0);
		if (e.key === 'End') return go(list.length - 1);
		// A heading's menu opens with Down itself; from any other control Down goes to the rows.
		if (e.key === 'ArrowDown' && !at.hasAttribute('aria-haspopup')) {
			e.preventDefault();
			const id = at.closest<HTMLElement>('[data-col]')?.dataset.col;
			const c = Math.max(0, shown.findIndex((s) => s.def.id === id));
			if (rows.items.length > 0) {
				sel.select(0, c);
				void focusActive();
			}
		}
	}

	/** The row's own buttons stay out of the Tab order (Shift+Enter presses the first). */
	function untab(node: HTMLElement) {
		const apply = () => node.querySelectorAll<HTMLElement>('a[href], button, input, select, textarea, [tabindex]').forEach((el) => el.setAttribute('tabindex', '-1'));
		apply();
		const seen = new MutationObserver(apply);
		seen.observe(node, { subtree: true, childList: true });
		return { destroy: () => seen.disconnect() };
	}

	function openActive() {
		const a = sel.active;
		const row = a ? rows.items[a.row] : undefined;
		if (row && rowHref) void goto(rowHref(row));
	}

	function finishEdit(move: 'down' | 'up' | 'left' | 'right' | 'stay') {
		sel.finish(move);
		void focusActive();
	}

	// The row is found by its id, never by where it was: a refresh may have moved it.
	async function commit(rowId: string, column: ColumnDef<Row>, value: unknown, move: 'down' | 'up' | 'left' | 'right' | 'stay') {
		const row = rows.get(rowId);
		finishEdit(move);
		if (!row || !column || !onedit) return;
		const patch = patchFor(column, value, row);
		const old = { value: valueOf(column, row), patch: before(patch, row) };
		const now = { value, patch };
		type V = typeof now;
		// What the server last said about this row (its `updated_at`): Undo sends THAT, so a newer
		// edit of the row, by anyone, makes the server refuse the Undo instead of overwriting it.
		let savedRow: Row = { ...row, ...patch };
		await saves.save<V>({
			key: `${row.id}:${column.id}`,
			label: column.label,
			before: old,
			after: now,
			show: describeValue(column, value, row),
			showBefore: describeValue(column, old.value, row),
			apply: (v) => {
				rows.patch(row.id, v.patch);
				rows.pin(row.id, v.patch);
			},
			write: async (v) => {
				const undo = v === old;
				const extra = await onedit({ row: undo ? savedRow : (rows.get(row.id) ?? row), column, value: v.value, undo });
				if (extra) {
					rows.patch(row.id, extra);
					savedRow = { ...savedRow, ...extra };
				}
			}
		});
		rows.unpin(row.id);
	}

	// ---- The view ------------------------------------------------------------------------------
	const sort = $derived(view.sort);
	// A heading too tight for its label and its small menu side by side (`headerMin` gives the menu
	// no room of its own: round 4, ui no. 1) is marked `data-tight`: its menu then comes over the
	// label's end on hover, on focus or while open, and is not drawn otherwise (CSS below). The mark
	// is put on the heading's own element, which HeadCell draws.
	let headrow = $state<HTMLElement>();
	const tightIds = $derived(
		new Set(noHover ? [] : shown.filter((s) => s.width < headerMin(s.def.label, measure) + MENU_ROOM + (sort?.column === s.def.id ? SORT_ROOM : 0)).map((s) => s.def.id))
	);
	$effect(() => {
		const ids = tightIds;
		headrow?.querySelectorAll<HTMLElement>('[role="columnheader"][data-col]').forEach((h) => h.toggleAttribute('data-tight', ids.has(h.dataset.col ?? '')));
	});
	const sortItems = $derived.by<import('../types').MenuEntry[]>(() => {
		const shownNow = shownIds(columns, view.columns.map((x) => x.id));
		const out: import('../types').MenuEntry[] = columns
			.filter((c) => c.sortable && shownNow.includes(c.id))
			.map((c) => ({ label: view.sort?.column === c.id ? `${c.label} (${view.sort.dir === 'asc' ? 'sorted up' : 'sorted down'})` : c.label, onselect: () => sortBy(c, 'cycle') }));
		if (view.sort) out.push({ type: 'separator' }, { label: 'Remove the sort', onselect: () => onviewchange(setSort(view, null)) });
		return out;
	});
	function sortBy(c: ColumnDef<Row>, d: 'asc' | 'desc' | null | 'cycle') {
		const next = d === 'cycle' ? nextSort(view.sort, c.id) : d ? { column: c.id, dir: d } : null;
		onviewchange(setSort(view, next));
	}
	function resizeTo(c: ColumnDef<Row>, w: number, final: boolean) {
		if (!final) return void (live = { ...live, [c.id]: w });
		const { [c.id]: _gone, ...rest } = live;
		live = rest;
		onviewchange(resize(view, c.id, w, columns));
	}

	let filterOpen = $state(false);
	let filterIndex = $state<number | null>(null);
	let filterColumn = $state<string | undefined>(undefined);
	let filterSeed = $state(0);
	function openFilter(column?: string, index: number | null = null) {
		filterColumn = column;
		filterIndex = index;
		filterSeed++;
		filterOpen = true;
	}
	// A chip that was removed takes its button with it: focus goes to the Filters button, on purpose.
	let filtersBtn = $state<HTMLElement>();
	const focusFilters = () => void tick().then(() => filtersBtn?.focus());
	function closeFilter() {
		filterOpen = false;
		filterIndex = null;
		filterColumn = undefined;
		filterSeed++;
	}
	function applyFilter(f: ViewFilter) {
		onviewchange(putFilter(view, f, filterIndex ?? undefined));
		closeFilter();
	}
	const nFilters = $derived(filterCount(view));
	const nBadge = $derived(nFilters + (phone && phoneFilters ? phoneFiltersOn : 0));
</script>

<div class="table" bind:this={root} data-testid="data-table">
	<div class="bar">
		{@render toolbar?.()}
		<Popover bind:open={filterOpen} label={filterIndex !== null ? 'Change filter' : 'Add a filter'} titled align="start" onOpenChange={(o) => !o && closeFilter()}>
			{#snippet trigger({ props })}
				<button {...props} bind:this={filtersBtn} type="button" class="btn quiet" data-testid="filters-button">
					Filters{#if nBadge} <span class="badge">{nBadge}</span><span class="sr-only"> on</span>{/if}
				</button>
			{/snippet}
			{#if phone && phoneFilters}
				<div class="pagefilters">{@render phoneFilters({ close: closeFilter })}</div>
			{/if}
			{#key filterSeed}
				<FilterEditor
					{columns}
					initial={filterIndex !== null ? view.filters[filterIndex] : null}
					column={filterColumn}
					onapply={applyFilter}
					oncancel={closeFilter}
				/>
			{/key}
		</Popover>
		{#if phone && sortable}
		<Menu label="Sort the {noun}" items={sortItems} align="start">
			{#snippet trigger({ props })}
				<button {...props} type="button" class="btn quiet" data-testid="phone-sort">Sort{#if sort}: {byId(columns, sort.column)?.label ?? ''}{/if}</button>
			{/snippet}
		</Menu>
		{/if}
		{#if !phone}
		<Popover label="Columns" titled align="start">
				{#snippet trigger({ props })}
					<button {...props} type="button" class="btn quiet" data-testid="columns-button">Columns</button>
				{/snippet}
				<ColumnsPanel {columns} {view} onchange={onviewchange} />
			</Popover>
		{/if}
		{#if phone && selectable && rows.items.length > 0}
			<!-- On the toolbar's row (UI round 2, no. 12: it stood alone on a row of its own). Its name
			     says what it does; no pressed state on top of it (UX round 2, no. 6). -->
			<button type="button" class="btn text pickbtn" onclick={() => pickMode(!picking)} data-testid="phone-select">{picking ? 'Done' : 'Select'}</button>
		{/if}
		{@render menu?.()}
	</div>

	{#if !phone && rows.items.length > 0}
		<!-- One short line; the whole sentence is behind "All keys" (UI round 2, no. 9: it was cut mid-word). -->
		<KeysHint text={keysLine({ editable: editable && !!onedit, selectable, rowNoun, rowAction: hasAct })} short={keysShort({ editable: editable && !!onedit, rowNoun })} />
	{/if}

	<FilterBar
	filters={view.filters}
	{columns}
	sort={sortable ? view.sort : null}
	onsort={(n) => onviewchange(setSort(view, n === null || !view.sort ? null : { ...view.sort, dir: view.sort.dir === 'asc' ? 'desc' : 'asc' }))}
	{viewbar}
		matching={rows.matching}
		total={rows.total}
		{noun}
		{singular}
		loaded={rows.items.length}
		complete={rows.ready && !rows.hasMore && !rows.error}
		loading={rows.loading}
		onremove={(i) => (onviewchange(removeFilter(view, i)), focusFilters())}
		onedit={(i) => openFilter(view.filters[i].column, i)}
		onclear={() => (onviewchange(clearFilters(view)), focusFilters())}
	/>

	{#if phone}
		{#if selectable && rows.items.length > 0 && picking}
			<div class="pickline">
				<label class="pickall"
					><input type="checkbox" aria-label="Select the rows that are loaded" checked={allLoaded} indeterminate={someLoaded} onchange={(e) => toggleAll(e.currentTarget.checked)} data-testid="pick-all-loaded" />
					Select all</label
				>
			</div>
		{/if}
		<!-- Only with rows: an empty list and its sentinel were two more gaps of the grid, so "Nobody
		     matches" stood 80 px under the toolbar on a phone, 48 on a desk (round 6, 8.8). -->
		{#if rows.items.length > 0}
			<ul class="phone" class:picking aria-label={label} data-testid="phone-rows">
				{#each rows.items as row (row.id)}
					<li class="prow" class:picked={picking && picked.has(row.id)}>
						{#if picking}
							<label class="ptick"><input type="checkbox" aria-label={`Select ${textOf(columns[0], row)}`} checked={picked.has(row.id)} onchange={() => toggleRow(row.id)} data-testid="pick-row" /></label>
						{/if}
						<div class="pbody">
							{#if phoneRow}{@render phoneRow(row)}{:else}{textOf(columns[0], row)}{/if}
						</div>
					</li>
				{/each}
			</ul>
			<div bind:this={sentinel} class="sentinel"></div>
		{/if}
	{:else if rows.items.length > 0}
		<span id={keysId} class="sr-only">{editable ? `Arrows move. Enter edits the cell, or opens the ${rowNoun} when the cell cannot be edited. Ctrl+Enter opens the ${rowNoun}. Space ticks the row.` : `Arrows move. Enter or Ctrl+Enter opens the ${rowNoun}. Space ticks the row.`}{hasAct ? ` Shift+Enter presses the ${rowNoun}'s button.` : ''} Up from the first row reaches the column headings.</span>
		<!-- svelte-ignore a11y_interactive_supports_focus -->
		<div
			bind:this={scroller}
			bind:clientWidth={boxW}
			class="scroller"
			role="grid"
			aria-label={label}
			aria-describedby={keysId}
			aria-rowcount={rowCount}
			aria-colcount={colCount}
			aria-multiselectable={selectable ? 'true' : undefined}
			class:stale={rows.loading && !rows.ready}
			aria-busy={rows.loading}
			style:max-height={`${gridH}px`}
			use:moreBelow
			style:--sticky-left={`${stickyLeft + (shown[0]?.width ?? 0)}px`}
			{onkeydown}
		>
			<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
			<div class="headrow" bind:this={headrow} role="row" aria-rowindex="1" title={small ? keysLine({ editable: editable && !!onedit, selectable, rowNoun, rowAction: hasAct }) : undefined} style:grid-template-columns={template} style:width={`${totalWidth}px`} onkeydown={headKey}>
				{#if selectable}
					<div class="tickhead" role="columnheader">
						<input
							type="checkbox"
							tabindex={-1}
							data-head-key
							aria-label="Select the rows that are loaded"
							checked={allLoaded}
							indeterminate={someLoaded}
							onchange={(e) => toggleAll(e.currentTarget.checked)}
							data-testid="pick-all-loaded"
						/>
					</div>
				{/if}
				{#each shown as s, i (s.def.id)}
					<HeadCell
						column={s.def}
						width={s.width}
						base={s.base}
						{sort}
						sortEnabled={sortable}
						canHide={!s.def.alwaysShown}
						sticky={i === 0 && nameSticky ? stickyLeft : null}
						onsort={(d) => sortBy(s.def, d)}
						onfilter={() => openFilter(s.def.id)}
						onhide={() => onviewchange(hideColumn(view, s.def.id, columns))}
						onresize={(w, final) => resizeTo(s.def, w, final)}
						onreorder={(from) => onviewchange(reorder(view, dropOn(shown.map((x) => x.def.id), from, s.def.id)))}
					/>
				{/each}
				{#if hasAct}<div role="columnheader" class="actionhead"><span class="sr-only">Actions</span></div>{/if}
			</div>

			<!-- The bulk bar floats over the foot of the grid: with rows ticked the list ends a bar's height later, so the last row is never under it. -->
			<div class="body" style:height={`${$virt.getTotalSize() + (selected.length > 0 || allMatching ? 80 : 0)}px`} style:width={`${totalWidth}px`}>
				<!-- Keyed by the row now at that place, not the virtualizer's own (older) key: a row that moves down one place keeps its element, so an open editor stays on its lead. -->
				{#each $virt.getVirtualItems() as vi (keyAt(vi.index))}
					{@const item = itemAt(vi.index)}
					{#if item?.kind === 'section'}
						<div class="srow" role="row" aria-rowindex={vi.index + 2} style:top={`${vi.start - ROW}px`} style:height={`${groupH}px`}>
							<div role="gridcell" aria-colspan={colCount} class="section">{item.label}</div>
						</div>
					{:else if item}
						{@const row = item.row}
						{@const r = item.index}
						<div
							class="row"
							class:picked={picked.has(row.id)}
							role="row"
							aria-rowindex={vi.index + 2}
							aria-selected={selectable ? picked.has(row.id) : undefined}
							style:top={`${vi.start - ROW}px`}
							style:height={`${rowH}px`}
							style:grid-template-columns={template}
							data-testid="table-row"
							data-held={rowHeld?.(row) ? 'true' : undefined}
						>
							{#if selectable}
								<div class="tick" role="gridcell">
									<input type="checkbox" tabindex="-1" aria-label={`Select ${textOf(shown[0].def, row)}`} checked={picked.has(row.id)} onchange={() => toggleRow(row.id)} data-testid="pick-row" />
								</div>
							{/if}
							{#each shown as s, c (s.def.id)}
								{@const active = sel.activeId === row.id && sel.active?.col === c}
								{@const key = `${row.id}:${s.def.id}`}
								<!-- svelte-ignore a11y_click_events_have_key_events -->
								<div
									class="cell"
									class:end={s.def.align === 'end'}
									class:sticky={c === 0 && nameSticky}
									class:active
									class:editable={canEdit(r, c)}
									class:late={s.def.tone?.(row) === 'late'}
									class:editing={active && sel.editing}
									style:left={c === 0 && nameSticky ? `${stickyLeft}px` : undefined}
									role="gridcell"
									tabindex={active || (!sel.active && r === 0 && c === 0) ? 0 : -1}
									aria-colindex={c + (selectable ? 2 : 1)}
									aria-busy={saves.isPending(key) || undefined}
									aria-invalid={saves.errors[key] ? 'true' : undefined}
									aria-readonly={!canEdit(r, c) || undefined}
									data-r={r}
									data-c={c}
									data-col={s.def.id}
									onfocus={() => sel.select(r, c)}
									onclick={() => sel.select(r, c)}
									ondblclick={() => (sel.select(r, c), sel.edit())}
								>
									{#if active && sel.editing}
										<CellEditor column={s.def} {row} typed={sel.typed} onsave={(v, move) => void commit(row.id, s.def, v, move)} oncancel={() => finishEdit('stay')} />
									{:else}
										{@const col = s.def}
										{#if col.cell}
											{@render col.cell({ row, column: col, value: valueOf(col, row) })}
										{:else if c === 0 && rowHref}
											<a class="name" href={rowHref(row)} tabindex="-1">{textOf(col, row)}</a>
										{:else}
											{@const t = textOf(col, row)}
											{#if t === ''}
												<span class="none" aria-hidden="true">–</span><span class="sr-only">{col.emptyWord ?? 'Empty'}</span>
											{:else}
												{#if col.tone?.(row) === 'late'}<span class="sr-only">Late: </span>{/if}
												<span class="txt" title={col.hint?.(row) ?? t}>{t}</span>
											{/if}
										{/if}
										{#if c === 0 && rowNote?.(row)}<span class="mark">{rowNote(row)}</span>{/if}
										{#if saves.errors[key]}<span class="sr-only">{saves.errors[key]}</span>{/if}
									{/if}
								</div>
							{/each}
							{#if hasAct}
								<div class="cell act" role="gridcell" use:untab>
									{#if rowActions}{@render rowActions(row)}{/if}
								</div>
							{/if}
						</div>
					{/if}
				{/each}
			</div>
		</div>
	{/if}

	{#if rows.error}
		<p class="state" role="alert" data-testid="table-error">
			{rows.error}
			<button type="button" class="btn text" onclick={() => void rows.retry()} data-testid="table-retry">Try again</button>
		</p>
	{:else if !rows.ready && rows.items.length === 0}
		<p class="state" role="status" data-testid="table-loading">Loading {noun}…</p>
	{:else if rows.ready && rows.items.length === 0}
		<div class="empty" data-testid="table-empty">
			{#if nFilters}
				<EmptyState line={filteredLine} action={{ label: 'Clear filters', onclick: () => (onviewchange(clearFilters(view)), focusFilters()) }} />
			{:else if empty}
				{@render empty()}
			{:else}
				<EmptyState line={emptyLine ?? `No ${noun} yet.`} />
			{/if}
		</div>
	{:else if rows.loading}
		<p class="state" role="status">Loading more…</p>
	{/if}
</div>

<style>
	[data-held] .cell:not(.act),
	[data-held] .cell :global(a) {
		color: var(--text-2);
	}
	.table {
		display: grid;
		gap: var(--space-3);
		min-width: 0;
	}
	.bar {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-3);
	}
	.badge {
		display: inline-block;
		min-width: 20px;
		padding: 0 6px;
		border-radius: var(--radius-round);
		background: var(--surface-3);
		font: var(--t-tiny);
		text-align: center;
	}
	.scroller {
		position: relative;
		overflow: auto;
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		scroll-padding-left: var(--sticky-left);
		scroll-padding-right: 80px;
		scroll-padding-top: var(--hit);
		overscroll-behavior: contain;
	}
	.scroller.stale {
		opacity: 0.55;
	}
	/* More rows below the box: its last 36 px fade out (the sidebar's cue), and a row reached by the
	   keyboard stops clear of the fade. */
	.scroller[data-more-bottom] {
		mask-image: linear-gradient(to bottom, #000 calc(100% - 36px), transparent);
		scroll-padding-bottom: 36px;
	}
	.pagefilters {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin-bottom: var(--space-3);
	}
	.headrow {
		position: sticky;
		top: 0;
		z-index: 4;
		display: grid;
		height: var(--hit);
		background: var(--bg);
	}
	/* Headings keep one line: a column is never narrower than its label (fit.ts \`headerMin\`; round
	   3, ui no. 4: two-line headings read as "Job / title"). Where a heading is tight
	   (\`data-tight\`, above) its small menu leaves the line: the label stays whole, and the menu
	   comes over the label's end on hover, on focus or while it is open (round 4, ui no. 1). Never
	   half a chevron. Where there is room the menu shows as always.
	   It comes over the heading's end padding, where the resize grip is, not over the label: there
	   it hid the label's last words and took the press meant to sort (round 5, ux 4). The grip of
	   such a heading narrows to the 8 px at the column's edge and lies over the menu, so both can
	   still be pressed (the menu also has Wider and Narrower). A finger has no hover: the menu is
	   not drawn, so it never takes the tap on the label. */
	.headrow :global(.head[data-tight] > .menu-btn) {
		position: absolute;
		inset-inline-end: 0;
		top: 50%;
		z-index: 1;
		transform: translateY(-50%);
		opacity: 0;
		background: var(--bg);
	}
	.headrow :global(.head[data-tight] > .grip) {
		z-index: 2;
		width: 8px;
	}
	.headrow :global(.head[data-tight] > .grip::after) {
		inset-inline-end: 3px;
	}
	@media (hover: none) {
		.headrow :global(.head[data-tight] > .menu-btn) {
			pointer-events: none;
		}
	}
	/* At rest a tight heading keeps a faint chevron in its end room, so it looks like its neighbours
	   (round 7, 6.7: "Next action" alone had none); the menu takes its place on hover or focus. */
	.headrow :global(.head[data-tight]::after) {
		content: '';
		position: absolute;
		inset-inline-end: 12px;
		top: 50%;
		width: 5px;
		height: 5px;
		margin-top: -4px;
		border-inline-end: 1.5px solid var(--text-2);
		border-block-end: 1.5px solid var(--text-2);
		transform: rotate(45deg);
		pointer-events: none;
	}
	.headrow :global(.head[data-tight]:is(:hover, :focus-within)::after),
	.headrow :global(.head[data-tight]:has(> .menu-btn[data-state='open'])::after) {
		display: none;
	}
	.headrow :global(.head[data-tight]:is(:hover, :focus-within) > .menu-btn),
	.headrow :global(.head[data-tight] > .menu-btn[data-state='open']) {
		opacity: 1;
	}
	.headrow :global(.head[data-tight] > .menu-btn:is(:hover, [data-state='open'])) {
		background: var(--surface-3);
	}
	.tickhead,
	.tick {
		position: sticky;
		left: 0;
		z-index: 3;
		display: flex;
		align-items: center;
		justify-content: center;
		background: var(--bg);
		border-bottom: 1px solid var(--border);
	}
	.tickhead {
		z-index: 5;
	}
	.actionhead {
		position: sticky;
		right: 0;
		z-index: 5;
		background: var(--bg);
		border-bottom: 1px solid var(--border);
	}
	.body {
		position: relative;
	}
	.row,
	.srow {
		position: absolute;
		inset-inline-start: 0;
		width: 100%;
	}
	.row {
		display: grid;
		background: var(--bg);
	}
	.row:hover,
	.row:hover .cell.act,
	.row:hover .cell.sticky,
	.row:hover .tick {
		background: var(--surface-1);
	}
	.row.picked,
	.row.picked .cell.act,
	.row.picked .cell.sticky,
	.row.picked .tick {
		background: var(--surface-2);
	}
	.cell {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-width: 0;
		padding: 0 var(--space-3);
		border-bottom: 1px solid var(--border);
		color: var(--text);
		font: var(--t-body);
		background: inherit;
	}
	.cell.end {
		justify-content: flex-end;
		font-variant-numeric: tabular-nums;
	}
	.cell.sticky {
		position: sticky;
		z-index: 2;
		font: var(--t-strong);
		color: var(--text-strong);
		background: var(--bg);
	}
	.cell:focus {
		outline: none;
	}
	/* A cell that can be changed shows it: an outline under the pointer and a small corner mark
	   (stronger on the row's hover and on the selected cell). The selected cell is outlined and tinted. */
	.cell.editable {
		position: relative;
	}
	.cell.sticky.editable {
		position: sticky;
	}
	.cell.editable::after {
		content: '';
		position: absolute;
		inset-block-start: 3px;
		inset-inline-end: 3px;
		width: 0;
		height: 0;
		border-block-start: 7px solid var(--control-line);
		border-inline-start: 7px solid transparent;
		opacity: 0;
		pointer-events: none;
	}
	.row:hover .cell.editable::after,
	.cell.editable.active::after {
		opacity: 1;
	}
	.cell.editable:hover {
		outline: 1px solid var(--control-line);
		outline-offset: -1px;
	}
	.cell.editable:hover::after {
		border-block-start-color: var(--text-strong);
	}
	.cell.active {
		outline: 2px solid var(--focus);
		outline-offset: -2px;
		background: var(--surface-2);
	}
	.cell.editing::after {
		display: none;
	}
	.cell.late .txt {
		color: var(--warning);
	}
	.none {
		color: var(--text-2);
	}
	.cell[aria-invalid='true'] {
		box-shadow: inset 0 0 0 2px var(--danger);
	}
	.cell.editing {
		overflow: visible;
		z-index: 6;
	}
	.cell.act {
		position: sticky;
		right: 0;
		z-index: 2;
		background: var(--bg);
		justify-content: flex-end;
		padding-inline: var(--space-3);
	}
	.txt,
	.name {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.name {
		color: var(--text-strong);
		text-decoration: none;
	}
	.name:hover {
		text-decoration: underline;
	}
	.mark {
		flex: none;
		font: var(--t-tiny);
		color: var(--text-2);
	}
	.section {
		grid-column: 1 / -1;
		position: sticky;
		left: 0;
		display: flex;
		align-items: center;
		height: 100%;
		padding: 0 var(--space-4);
		font: var(--t-label);
		color: var(--text-2);
		background: var(--surface-1);
		border-bottom: 1px solid var(--border);
	}
	.srow {
		display: block;
	}
	.state {
		margin: 0;
		color: var(--text-2);
	}
	.empty {
		padding: var(--space-5) 0;
	}
	.phone {
		display: grid;
		margin: 0;
		padding: 0;
		list-style: none;
	}
	/* Ticking: the last rows stay above the bulk bar that floats at the foot. */
	.phone.picking {
		padding-bottom: 160px;
	}
	.prow {
		content-visibility: auto;
		contain-intrinsic-size: auto 72px;
		border-bottom: 1px solid var(--border);
	}
	.phone.picking .prow {
		display: grid;
		grid-template-columns: var(--hit) minmax(0, 1fr);
		align-items: center;
	}
	.prow.picked {
		background: var(--surface-2);
	}
	.pbody {
		min-width: 0;
	}
	.ptick,
	.pickall {
		display: inline-flex;
		align-items: center;
		justify-content: center;
		min-width: var(--hit);
		min-height: var(--hit);
	}
	.pickall {
		gap: var(--space-2);
		justify-content: flex-start;
		color: var(--text-strong);
	}
	.pickline {
		display: flex;
		align-items: center;
		justify-content: flex-end;
		gap: var(--space-3);
	}
	.pickall {
		margin-inline-end: auto;
	}
	@media (max-width: 767px) {
		.bar {
			gap: var(--space-2);
		}
		/* A phone (UI round 2, no. 12): the search on the first row, with the page's "…" beside it;
		   View, Filters, Sort and Select on the next. A page's search is `.search` in its toolbar. */
		.bar :global(.search) {
			order: -2;
			flex: 1 1 calc(100% - var(--hit) - var(--space-2));
			max-width: none;
		}
		.bar > :global(.btn.icon) {
			order: -1;
		}
		/* Four buttons share the second row: a little less padding each, and Select's words alone
		   (still 44 px tall), so the view's name is not cut on a 390 px phone. */
		.bar > :global(.btn:not(.icon)),
		.bar :global(.switcher .btn) {
			padding-inline: var(--space-2);
		}
		/* Svelte scopes the second class with :where(), so the button's own classes carry the weight
		   over the rule above. */
		.bar > .btn.text.pickbtn {
			margin-left: auto;
			padding-inline: 0;
		}
	}
	.sentinel {
		height: 1px;
	}
</style>
