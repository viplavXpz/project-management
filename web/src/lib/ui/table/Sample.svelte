<script lang="ts">
	/**
	 * A sample table on the dev kit page, with fake people held in memory: filters, columns, a view
	 * switcher, cell editing (the name "Refuse" is refused, to see the put-back), a bulk bar and
	 * 400 rows. It is also the page the browser spec `tests/e2e/data-table.spec.ts` drives. It is
	 * the shortest example of how a page wires DataTable, Rows, the views and the bulk bar.
	 */
	import BulkBar, { type BulkField, type BulkResult } from './BulkBar.svelte';
	import DataTable, { type CellChange } from './DataTable.svelte';
	import ViewSwitcher from './ViewSwitcher.svelte';
	import { type ColumnDef } from './columns';
	import { Rows, type Page } from './rows.svelte';
	import { type View, type ViewFilter, builtIn, clean, fromAddress, sameView, toAddress } from './view';

	interface Person {
		id: string;
		name: string;
		company: string;
		status: string;
		follow_up_on: string | null;
		tries: number;
		country: string;
		do_not_contact: boolean;
		note: string;
	}

	const STATUSES = [
		{ value: 'new_lead', label: 'New lead' },
		{ value: 'call_back', label: 'Call back' },
		{ value: 'not_interested', label: 'Not interested' }
	];
	const FIRST = ['Anita', 'Arjun', 'Bela', 'Chetan', 'Divya', 'Esha', 'Farid', 'Gita', 'Hari', 'Isha'];
	const LAST = ['Rao', 'Das', 'Nair', 'Shah', 'Iyer', 'Khan', 'Menon', 'Patel'];
	const COMPANIES = ['Brightleaf', 'Lumen Audio', 'Northwind', 'Tidepool'];
	const all: Person[] = Array.from({ length: 400 }, (_, i) => ({
		id: `p${String(i + 1).padStart(3, '0')}`,
		name: `${FIRST[i % FIRST.length]} ${LAST[(i * 3) % LAST.length]} ${Math.floor(i / 10) + 1}`,
		company: COMPANIES[i % COMPANIES.length],
		status: STATUSES[i % 3].value,
		follow_up_on: i % 4 === 0 ? null : `2026-12-${String(1 + (i % 28)).padStart(2, '0')}`,
		tries: i % 6,
		country: ['IN', 'AE', '', 'IN'][i % 4],
		do_not_contact: i % 17 === 0,
		note: i % 5 === 0 ? 'Asked for a quote' : ''
	}));

	const columns: ColumnDef<Person>[] = [
		{ id: 'name', label: 'Name', kind: 'text', sortable: true, filterable: true, editable: true, width: 220, minWidth: 120, alwaysShown: true, defaultShown: true },
		{ id: 'company', label: 'Company', kind: 'text', sortable: true, filterable: true, editable: true, width: 160, minWidth: 100, defaultShown: true },
		{ id: 'status', label: 'Status', kind: 'choice', sortable: true, filterable: true, editable: true, width: 150, minWidth: 100, defaultShown: true, options: STATUSES },
		{ id: 'follow_up', label: 'Next action', kind: 'date', sortable: true, filterable: true, editable: true, width: 150, minWidth: 110, defaultShown: true, field: 'follow_up_on' },
		{ id: 'tries', label: 'Tries', kind: 'number', sortable: true, filterable: true, editable: false, width: 90, minWidth: 70, align: 'end' },
		{
			id: 'country',
			label: 'Country',
			kind: 'choice',
			sortable: true,
			filterable: true,
			editable: true,
			width: 130,
			minWidth: 90,
			options: [{ value: 'IN', label: 'India' }, { value: 'AE', label: 'UAE' }],
			emptyLabel: 'No country'
		},
		{ id: 'do_not_contact', label: 'Do not contact', kind: 'yes_no', sortable: true, filterable: true, editable: true, width: 150, minWidth: 100 },
		{ id: 'note', label: 'Last note', kind: 'text', sortable: false, filterable: true, editable: false, width: 200, minWidth: 100, defaultShown: true }
	];

	// ---- the fake server -----------------------------------------------------------------------
	const today = '2026-12-13';
	function matches(p: Person, f: ViewFilter): boolean {
		const col = columns.find((c) => c.id === f.column)!;
		const v = (p as unknown as Record<string, unknown>)[col.field ?? col.id];
		const s = v === null || v === undefined ? '' : String(v);
		switch (f.cond) {
			case 'contains': return s.toLowerCase().includes((f.values[0] ?? '').toLowerCase());
			case 'not_contains': return !s.toLowerCase().includes((f.values[0] ?? '').toLowerCase());
			case 'empty': return s === '';
			case 'not_empty': return s !== '';
			case 'any_of': return f.values.some((x) => (x === '_none' ? s === '' : x === s));
			case 'none_of': return !f.values.some((x) => (x === '_none' ? s === '' : x === s));
			case 'eq': return Number(s) === Number(f.values[0]);
			case 'gte': return Number(s) >= Number(f.values[0]);
			case 'lte': return Number(s) <= Number(f.values[0]);
			case 'between': return Number(s) >= Number(f.values[0]) && Number(s) <= Number(f.values[1]);
			case 'late': return s !== '' && s < today;
			case 'today': return s === today;
			case 'before': return s !== '' && s < f.values[0];
			case 'after': return s !== '' && s > f.values[0];
			case 'yes': return v === true;
			case 'no': return v === false;
			default: return true;
		}
	}
	function select(params: URLSearchParams): Person[] {
		const { filters, sort } = fromAddress(params);
		const q = (params.get('q') ?? '').toLowerCase();
		let list = all.filter((p) => (!q || p.name.toLowerCase().includes(q)) && (filters ?? []).every((f) => matches(p, f)));
		if (sort) {
			const col = columns.find((c) => c.id === sort.column)!;
			const key = (p: Person) => String((p as unknown as Record<string, unknown>)[col.field ?? col.id] ?? '');
			const dir = sort.dir === 'asc' ? 1 : -1;
			list = list.slice().sort((a, b) => {
				const ka = key(a), kb = key(b);
				if (ka === '' && kb !== '') return 1; // empty last in both directions
				if (kb === '' && ka !== '') return -1;
				return (col.kind === 'number' ? Number(ka) - Number(kb) : ka.localeCompare(kb)) * dir || a.id.localeCompare(b.id);
			});
		}
		return list;
	}
	const wait = (ms = 80) => new Promise((r) => setTimeout(r, ms));
	const rows = new Rows<Person>(async (query, cursor): Promise<Page<Person>> => {
		await wait();
		const list = select(new URLSearchParams(query));
		const from = cursor ? Number(cursor) : 0;
		const items = list.slice(from, from + 100).map((p) => ({ ...p }));
		const next = from + 100 < list.length ? String(from + 100) : null;
		return cursor ? { items, next_cursor: next } : { items, next_cursor: next, total: all.length, matching: list.length };
	});

	// ---- the page's state ----------------------------------------------------------------------
	const base = builtIn('All people', columns);
	interface Stored { id: string; name: string; view: View }
	let stored = $state<Stored[]>([]);
	let currentId = $state<string | null>(null);
	let saved = $state<View>(base);
	let view = $state<View>(base);
	let q = $state('');
	let selected = $state<string[]>([]);
	let allMatching = $state(false);
	let droppedCount = $state(0);

	const changed = $derived(!sameView(view, saved));
	const query = $derived.by(() => {
		const p = toAddress(view);
		if (q.trim()) p.set('q', q.trim());
		return p.toString();
	});
	$effect(() => void rows.reset(query));

	function open(id: string | null) {
		const s = stored.find((x) => x.id === id);
		const r = clean(s ? s.view : base, columns);
		droppedCount = r.dropped.length;
		currentId = id;
		saved = r.view;
		view = structuredClone(r.view);
	}
	function saveAs(name: string) {
		const id = `v${stored.length + 1}`;
		stored.push({ id, name, view: structuredClone($state.snapshot(view)) as View });
		currentId = id;
		saved = structuredClone($state.snapshot(view)) as View;
	}

	async function onedit(c: CellChange<Person>) {
		await wait();
		if (c.column.id === 'name' && String(c.value) === 'Refuse') throw new Error('That name is not allowed.');
		const p = all.find((x) => x.id === c.row.id)!;
		(p as unknown as Record<string, unknown>)[c.column.field ?? c.column.id] = c.value === '' ? null : c.value;
	}

	const fields: BulkField[] = [
		{ id: 'status', label: 'Status', kind: 'choice', options: STATUSES, describe: (v) => STATUSES.find((s) => s.value === v)?.label ?? String(v) },
		{ id: 'follow_up', label: 'Next action', kind: 'date', describe: (v) => (v ? String(v) : 'no date') }
	];
	async function onapply(f: BulkField, value: unknown): Promise<BulkResult> {
		await wait();
		const ids = allMatching ? select(new URLSearchParams(query)).map((p) => p.id) : selected;
		for (const p of all.filter((x) => ids.includes(x.id))) {
			if (f.id === 'status') p.status = String(value);
			else p.follow_up_on = value ? String(value) : null;
		}
		selected = [];
		allMatching = false;
		await rows.refresh();
		return { changed: ids.length, requested: ids.length, left_out: [], undo_id: null };
	}
	/** A colleague adds a lead that sorts first, and the page reads again (what a live update does). */
	async function liveUpdate() {
		all.unshift({ id: `p${900 + all.length}`, name: '0 Added by a colleague', company: 'Brightleaf', status: 'new_lead', follow_up_on: null, tries: 0, country: 'IN', do_not_contact: false, note: '' });
		await rows.refresh();
	}
	const bulkCount = $derived(allMatching ? (rows.matching ?? selected.length) : selected.length);
</script>

<section class="sample" aria-labelledby="k-table" data-testid="kit-table">
	<h2 id="k-table">Data table</h2>
	<!-- The bar's anchor sits in the same box as the table, so it takes no row (and no gap) of the section. -->
	<div class="stage">
	<DataTable {columns} {view} onviewchange={(v) => (view = v)} {rows} label="Sample people" noun="people" rowHref={(r) => `#${r.id}`} bind:selected bind:allMatching {onedit}>
		{#snippet toolbar()}
			<button type="button" class="btn quiet" data-testid="sample-live-update" onclick={() => void liveUpdate()}>Simulate a live update</button>
			<input class="input search" type="search" placeholder="Search names" aria-label="Search names" bind:value={q} data-testid="table-search" />
			<ViewSwitcher
				views={stored.map((s) => ({ id: s.id, name: s.name, team: false, mine: true, can_edit: true, starts_here: false }))}
				{currentId}
				builtInName="All people"
				{changed}
				{droppedCount}
				onpick={open}
				onsave={() => {
					const s = stored.find((x) => x.id === currentId);
					if (s) s.view = structuredClone($state.snapshot(view)) as View;
					saved = structuredClone($state.snapshot(view)) as View;
				}}
				ondiscard={() => (view = structuredClone($state.snapshot(saved)) as View)}
				onsaveas={saveAs}
				onrename={(id, name) => {
					const s = stored.find((x) => x.id === id);
					if (s) s.name = name;
				}}
				ondelete={(id) => {
					stored = stored.filter((x) => x.id !== id);
					if (currentId === id) open(null);
				}}
				onshare={() => {}}
				onstart={() => {}}
			/>
		{/snippet}
	</DataTable>
	<BulkBar count={bulkCount} matching={rows.matching} {allMatching} {fields} noun="people" onselectall={() => (allMatching = true)} onclear={() => ((selected = []), (allMatching = false))} {onapply} />
	</div>
</section>

<style>
	.sample {
		margin-top: var(--space-6);
		display: grid;
		gap: var(--space-3);
	}
	.stage {
		display: block;
	}
	.search {
		width: 240px;
	}
</style>
