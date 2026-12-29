<script lang="ts">
	// The Companies table: filters for each kind of column, sort, a choice of columns, saved views,
	// and editing in the cell, through the company endpoints the company page already uses.
	import { onMount, untrack } from 'svelte';
	import { goto, replaceState } from '$app/navigation';
	import { page } from '$app/state';
	import { listSearch } from '$lib/ui/table/address';
	import { api, sendJson } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
	import Duplicates from '$lib/companies/Duplicates.svelte';
	import StageFilter from '$lib/companies/StageFilter.svelte';
	import { companyColumns, patchField, peopleText, stageChoice, withStage, type CompanyRow, type StageChoice } from '$lib/sales/companies/table/columns';
	import AddCompany from '$lib/sales/companies/AddCompany.svelte';
	import { marketLabel, type Market } from '$lib/sales/market';
	import { inTab, tabFromAddress, tabParam, withoutMarket } from '$lib/sales/market-tabs';
	import MarketTabs from '$lib/sales/MarketTabs.svelte';
	import { ApiFail, createView, deleteView, failOf, patchView, putLast, saveView } from '$lib/sales/companies/table/views-api';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import OverflowMenu from '$lib/ui/OverflowMenu.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import DataTable, { type CellChange } from '$lib/ui/table/DataTable.svelte';
	import ViewChanged from '$lib/ui/table/ViewChanged.svelte';
	import ViewSwitcher from '$lib/ui/table/ViewSwitcher.svelte';
	import { Rows, countText, type Page } from '$lib/ui/table/rows.svelte';
	import {
		type View,
		type ViewRow,
		builtIn,
		clean,
		fromAddress,
		filterToken,
	fromDocument,
		merge,
		sameView,
		toAddress
	} from '$lib/ui/table/view';

	let { data } = $props();
	let adding = $state(false);

	const caps = $derived<string[]>(data.me.sales_caps ?? []);
	const seeAll = $derived(caps.includes('sales.see_all'));
	const canSettings = $derived(caps.includes('sales.settings'));
	// The previous API has no views, sort or filters: the page then works as a plain list.
	const preview = $derived(!!data.me.preview_of);
	const legacy = $derived(data.views === null);

	// "India | International" for who sees both markets; the previous API cannot filter by it.
	const tabbed = $derived(!legacy && (data.me.sales_markets?.length ?? 0) > 1);
	let tab = $state<Market>('india');
	const columns = $derived(companyColumns({ legacy, editable: !preview }).map((c) => (tabbed && c.id === 'market' ? { ...c, filterable: false } : c)));
	const base = $derived(builtIn('Standard', columns));

	// ---- Views ---------------------------------------------------------------------------------
	let stored = $state<ViewRow[]>([]);
	let teamStartId = $state<string | null>(null);
	let currentId = $state<string | null>(null);
	let saved = $state<View>({ name: 'Standard', columns: [], sort: null, filters: [] });
	let view = $state<View>({ name: 'Standard', columns: [], sort: null, filters: [] });
	let droppedCount = $state(0);
	let busy = $state(false);
	let q = $state('');
	let qText = $state('');
	let timer: ReturnType<typeof setTimeout> | undefined;

	const copy = (v: View): View => structuredClone($state.snapshot(v)) as View;

	/** A view row, cleaned against the columns this person has. */
	function opened(row: ViewRow | undefined): { view: View; dropped: number } {
		if (!row) return { view: copy(base), dropped: 0 };
		const doc = fromDocument(row.name, row.view);
		const r = clean(tabbed ? { ...doc, filters: withoutMarket(doc.filters) } : doc, columns);
		return { view: r.view, dropped: r.dropped.length + (row.dropped?.length ?? 0) };
	}

	/** Open an address: its own sort and filters over
	 *  the view it starts from. A bare address is that view as saved. */
	function lookAt(params: URLSearchParams, startRow: ViewRow | undefined) {
		q = qText = (params.get('q') ?? '').slice(0, 100);
		const start = opened(startRow);
		const said = legacy ? null : fromAddress(new URLSearchParams(params.toString()));
		const address = said && tabbed && said.filters ? { ...said, filters: withoutMarket(said.filters) } : said;
		tab = tabFromAddress(params);
		const merged = merge(base, startRow ? start.view : null, address);
		// A filter that came from the address keeps a value that is not offered (a rep who left).
		const own = new Set((address?.filters ?? []).map(filterToken));
		const r = clean(merged.view, columns, (f) => own.has(filterToken(f)));
		currentId = startRow?.id ?? null;
		saved = copy(startRow ? start.view : base);
		view = copy(r.view);
		droppedCount = start.dropped + r.dropped.length;
	}

	// First look: the address over the person's last view, over the team's start, over the built-in one.
	untrack(() => {
		const answer = data.views;
		stored = answer ? [...answer.views, ...answer.team] : [];
		teamStartId = answer?.team_start_id ?? null;
		lookAt(new URLSearchParams(listSearch()), stored.find((v) => v.id === answer?.last_view_id) ?? stored.find((v) => v.id === answer?.team_start_id));
	});

	const changed = $derived(!sameView(view, saved));
	const items = $derived(stored.map(({ id, name, team, mine, can_edit, starts_here }) => ({ id, name, team, mine, can_edit, starts_here })));

	function open(id: string | null) {
		const row = stored.find((v) => v.id === id);
		const r = opened(row);
		currentId = row?.id ?? null;
		saved = copy(r.view);
		view = copy(r.view);
		droppedCount = r.dropped;
		void putLast(currentId);
	}

	/** Run a call that talks to the views; say plainly when it is refused. */
	async function guarded(work: () => Promise<void>) {
		busy = true;
		try {
			await work();
		} catch (e) {
			toast(e instanceof ApiFail ? e.message : 'That could not be done. Try again.', 'error');
		} finally {
			busy = false;
		}
	}
	const replace = (row: ViewRow) => (stored = stored.map((v) => (v.id === row.id ? row : v)));

	const onsave = () =>
		guarded(async () => {
			if (!currentId) return;
			replace(await saveView(currentId, view));
			saved = copy(view);
		});
	const onsaveas = (name: string) =>
		guarded(async () => {
			const row = await createView(name, view);
			stored = [...stored, row];
			currentId = row.id;
			saved = copy(view);
			void putLast(row.id);
		});
	const onrename = (id: string, name: string) =>
		guarded(async () => {
			replace(await patchView(id, { name }));
		});
	const ondelete = (id: string) =>
		guarded(async () => {
			await deleteView(id);
			stored = stored.filter((v) => v.id !== id);
			if (teamStartId === id) teamStartId = null;
			if (currentId === id) open(null);
		});
	const onshare = (id: string, team: boolean) =>
		guarded(async () => {
			replace(await patchView(id, { team }));
		});
	const onstart = (id: string) =>
		guarded(async () => {
			const row = await patchView(id, { starts_here: true });
			stored = stored.map((v) => (v.id === row.id ? row : { ...v, starts_here: false }));
			teamStartId = id;
		});

	/** "Save as the team's default": the view as it is on screen becomes the team view people start on. */
	const makeTeamDefault = () =>
		guarded(async () => {
			const row = currentId ? stored.find((v) => v.id === currentId) : undefined;
			if (row?.team && row.can_edit) {
				// Already a team view: keep what is on screen in it, and start people there.
				await saveView(row.id, view);
				const started = await patchView(row.id, { starts_here: true });
				stored = stored.map((v) => (v.id === row.id ? started : { ...v, starts_here: false }));
				teamStartId = row.id;
				saved = copy(view);
				toast(`${row.name} is where new people start.`);
				return;
			}
			const made = await createView(view.name || 'Standard', view, true);
			const started = await patchView(made.id, { starts_here: true });
			stored = [...stored.map((v) => ({ ...v, starts_here: false })), started];
			teamStartId = started.id;
			toast(`${started.name} is now the team’s default view.`);
		});

	// ---- Rows ----------------------------------------------------------------------------------
	const rows = new Rows<CompanyRow>(async (query, cursor) => {
		const p = new URLSearchParams(query);
		p.set('limit', '100');
		if (cursor) p.set('cursor', cursor);
		const res = await api(fetch, `/api/sales/companies?${p}`);
		if (!res.ok) throw await failOf(res);
		return (await res.json()) as Page<CompanyRow>;
	});
	const queryOf = (v: Pick<View, 'sort' | 'filters'>, ...more: string[]) => {
		const p = legacy ? new URLSearchParams() : toAddress(v);
		if (q.trim()) p.set('q', q.trim());
		return [p.toString(), ...more].filter(Boolean).join('&');
	};
	const query = $derived(queryOf(inTab(view, tabbed ? tab : null, 'companies')));
	$effect(() => void rows.reset(query));

	// The address follows the sort, the filters and the search, so a link can be sent; an address
	// that changes from outside (the sidebar's bare link, an old link) is opened as a new look.
	let written = $state<string | null>(null);
	$effect(() => {
		const search = page.url.search;
		untrack(() => {
			if (written === null || search === written) return;
			written = search;
			lookAt(new URLSearchParams(listSearch()), stored.find((v) => v.id === currentId));
		});
	});
	$effect(() => {
		const own = queryOf(view, tabParam(tabbed ? tab : null));
		const next = own ? `?${own}` : '';
		untrack(() => {
			// The real address: a shallow replaceState leaves `page.url` as it was opened, so going
			// back to no filters at all would otherwise never be written.
			if (next === location.search) return void (written = next);
			written = next;
			try {
				replaceState(`${page.url.pathname}${next}`, page.state);
			} catch {
				/* the router is not ready yet; the next change writes it */
			}
		});
	});

	function typing() {
		clearTimeout(timer);
		timer = setTimeout(() => (q = qText.trim()), 250);
	}

	// A live hint (someone changed a company or a lead): read the pages on screen again.
	onMount(() => onLive(['sales_today'], () => void rows.refresh()));

	// ---- Editing -------------------------------------------------------------------------------
	/** The company's own stamp: the row's, else read it (the previous list does not carry one). */
	async function stampOf(row: CompanyRow): Promise<string> {
		if (row.updated_at) return row.updated_at;
		const res = await api(fetch, `/api/sales/companies/${row.id}`);
		if (!res.ok) throw await failOf(res);
		return ((await res.json()) as { updated_at: string }).updated_at;
	}

	async function onedit(c: CellChange<CompanyRow>): Promise<Partial<CompanyRow> | void> {
		const field = patchField(c.column.id);
		if (!field) throw new Error('That cannot be changed here.');
		const res = await sendJson(fetch, 'PATCH', `/api/sales/companies/${c.row.id}`, {
			updated_at: await stampOf(c.row),
			[field]: c.value == null ? '' : String(c.value).trim()
		});
		if (!res.ok) {
			const fail = await failOf(res);
			if (fail.code === 'stale') void rows.refresh();
			throw fail;
		}
		const d = (await res.json()) as CompanyRow;
		return { updated_at: d.updated_at, [field]: d[field] } as Partial<CompanyRow>;
	}

	// ---- The "..." menu ------------------------------------------------------------------------
	function download() {
		if ((rows.matching ?? 0) > 50000) {
			toast('That is more than 50,000 rows. Narrow the filter first, then try again.', 'error');
			return;
		}
		const p = new URLSearchParams(query);
		p.set('columns', view.columns.map((c) => c.id).join(','));
		const a = document.createElement('a');
		a.href = `/api/sales/companies/export?${p}`;
		a.download = '';
		a.setAttribute('data-sveltekit-reload', '');
		document.body.append(a);
		a.click();
		a.remove();
	}
	const menuItems = $derived.by<MenuEntry[]>(() => {
		if (legacy) return [];
		const out: MenuEntry[] = [];
		if (canSettings && !preview) out.push({ label: 'Save as the team’s default', onselect: () => void makeTeamDefault() });
		if (teamStartId && stored.some((v) => v.id === teamStartId)) out.push({ label: 'Back to the team’s default', onselect: () => open(teamStartId) });
		// Only for who sees the whole team: the server refuses anyone else.
		if (seeAll) out.push({ label: 'Download these rows (CSV)', onselect: download });
		return out;
	});
	// Prospect / Client: the "stage" filter of the view, set by three buttons.
	const stage = $derived<StageChoice>(stageChoice(view.filters));
	const setStage = (to: StageChoice) => (view = { ...copy(view), filters: withStage(copy(view).filters, to) });
	const detail = (c: CompanyRow) => [c.segment, c.location].filter(Boolean).join(' · ');
</script>

<svelte:head><title>Companies · Sales</title></svelte:head>

{#snippet marketTabs()}
	<MarketTabs value={tab} table="companies" query={queryOf({ sort: null, filters: view.filters })} matching={rows.ready ? rows.matching : null} onpick={(to) => (tab = to)} />
{/snippet}

<PageHeader title="Companies" meta={rows.ready && view.filters.length === 0 ? countText(rows, 'companies', 'company', !!q.trim()) : ''} status={tabbed ? marketTabs : undefined}>
	{#snippet side()}
		{#if !preview}<button type="button" class="btn" onclick={() => (adding = true)} data-testid="add-company">Add company</button>{/if}
	{/snippet}
</PageHeader>

<AddCompany bind:open={adding} onsaved={(id) => goto(`/companies/${id}`)} />

{#if seeAll && data.duplicates.length > 0}<Duplicates groups={data.duplicates} />{/if}

{#snippet viewbar()}
	<ViewChanged current={items.find((v) => v.id === currentId)} canShare={canSettings && !preview} {busy} {onsave} ondiscard={() => (view = copy(saved))} {onsaveas} />
{/snippet}

{#snippet empty()}
	<EmptyState line={q.trim() ? 'No company matches that search.' : tabbed ? `No ${marketLabel(tab)} companies yet.` : 'No companies yet.'} />
{/snippet}

{#snippet phoneRow(c: CompanyRow)}
	<a class="phone-row" href="/companies/{c.id}" data-testid="company-row">
		<span class="phone-name">{c.name}</span>
		<span class="phone-sub">{[c.client_since ? 'Client' : 'Prospect', peopleText(c.people_count), c.open_leads != null ? `${c.open_leads} open` : '', detail(c)].filter(Boolean).join(' · ')}</span>
	</a>
{/snippet}

<DataTable
	rowNoun="company"
	{columns}
	{view}
	onviewchange={(v) => (view = v)}
	{rows}
	label="Companies"
	noun="companies"
	rowHref={(c) => `/companies/${c.id}`}
	selectable={false}
	editable={!preview}
	{onedit}
	{phoneRow}
	{empty}
	viewbar={changed ? viewbar : undefined}
>
	{#snippet toolbar()}
		<label class="search">
			<span class="sr-only">Search companies</span>
			<input type="search" class="input" placeholder="Company name" maxlength="100" bind:value={qText} oninput={typing} data-testid="company-search" />
		</label>
		{#if !legacy}
			<StageFilter value={stage} onchange={setStage} />
			<ViewSwitcher
				views={items}
				{currentId}
				builtInName="Standard"
				{changed}
				canShare={canSettings && !preview}
				{droppedCount}
				{busy}
				actions="elsewhere"
				onpick={open}
				{onsave}
				ondiscard={() => (view = copy(saved))}
				{onsaveas}
				{onrename}
				{ondelete}
				{onshare}
				{onstart}
			/>
		{/if}
	{/snippet}
	{#snippet menu()}
		{#if menuItems.length}
			<OverflowMenu label="More for the companies table" items={menuItems} testid="companies-menu" />
		{/if}
	{/snippet}
</DataTable>

<style>
	/* A small basis, so the toolbar stays one line at 1093 and 1280; it grows into what is left. */
	.search {
		flex: 1 1 10rem;
		min-width: 0;
		max-width: 28rem;
	}
	.search input {
		width: 100%;
	}
	/* A phone: the search has its own row, then the stage chips, then View, Filters and Sort. */
	@media (max-width: 767px) {
		.search {
			flex-basis: 100%;
			max-width: none;
		}
	}
	.phone-row {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		min-height: 72px;
		padding: var(--space-3) var(--space-1);
		justify-content: center;
		color: inherit;
		text-decoration: none;
	}
	.phone-name {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.phone-sub {
		font: var(--t-label);
		color: var(--text-2);
	}
</style>
