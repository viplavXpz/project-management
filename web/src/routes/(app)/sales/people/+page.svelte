<script lang="ts">
	// The People table: filters for each kind of column, sort, a choice of columns, saved views,
	// editing in the cell and changing several people at once, all through the endpoints the lead's
	// page already uses (a cell can do nothing the page cannot). The rows are read here, in the
	// browser, 100 at a time; the load only checks who may be here and reads the choices.
	//
	// Against the previous API (no views, no `f`) the page still works: it asks in the old
	// parameters, draws no view switcher and says which filters it cannot apply yet.
	import { onMount, untrack } from 'svelte';
	import { goto, replaceState } from '$app/navigation';
	import { page } from '$app/state';
	import { listSearch } from '$lib/ui/table/address';
	import { api, postJson } from '$lib/api/client';
	import { rowDay } from '$lib/format';
	import { onLive } from '$lib/live/connection.svelte';
	import { canAssign, ownerText } from '$lib/sales/people/assign';
	import PersonForm from '$lib/sales/people/PersonForm.svelte';
	import { repZone } from '$lib/sales/rep-zone';
	import BulkStatusPicker from '$lib/sales/people/table/BulkStatusPicker.svelte';
	import ApolloFetchButton from '$lib/sales/imports/ApolloFetchButton.svelte';
	import CompanyCell from '$lib/sales/people/table/CompanyCell.svelte';
	import FollowUpCell from '$lib/sales/people/table/FollowUpCell.svelte';
	import NumbersCell from '$lib/sales/people/table/NumbersCell.svelte';
	import OwnerCell from '$lib/sales/people/table/OwnerCell.svelte';
	import PhoneRow from '$lib/sales/people/table/PhoneRow.svelte';
	import StatusCell from '$lib/sales/people/table/StatusCell.svelte';
	import { assignPerson, failOf, patchPerson, postStatus } from '$lib/sales/people/table/api';
	import {
		type CompanyValue,
		type FollowUpValue,
		nextActionPatch,
		type PersonRow,
		type StatusValue,
		patchField,
		peopleColumns,
		statusFitWidth
	} from '$lib/sales/people/table/columns';
	import {
		addressKeeper,
		addressSay,
		bulkChange,
		bulkTarget,
		exportHref,
		legacyNote,
		ownerMoveSentence,
		peopleQuery,
		refusalSentence,
		searchOf,
		toLegacyQuery
	} from '$lib/sales/people/table/query';
	import { ViewFail, createView, deleteView, patchView, putLast, saveView } from '$lib/sales/people/table/views-api';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import OverflowMenu from '$lib/ui/OverflowMenu.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { usePhone } from '$lib/ui/width.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import BulkBar, { type BulkField, type BulkResult, type ConfirmWords } from '$lib/ui/table/BulkBar.svelte';
	import type { CellContext, ColumnDef, EditorContext } from '$lib/ui/table/columns';
	import DataTable, { type CellChange } from '$lib/ui/table/DataTable.svelte';
	import ViewChanged from '$lib/ui/table/ViewChanged.svelte';
	import ViewSwitcher from '$lib/ui/table/ViewSwitcher.svelte';
	import { Rows, countText, type Page } from '$lib/ui/table/rows.svelte';
	import { QUICK_VIEWS, quickView, type QuickView } from '$lib/ui/table/quick-views';
	import { type View, type ViewRow, builtIn, clean, fromDocument, merge, sameView } from '$lib/ui/table/view';

	import { marketLabel, ownerOptions, type Market, type MarketRep } from '$lib/sales/market';
	import { inTab, tabFromAddress, tabParam, withoutMarket } from '$lib/sales/market-tabs';
	import MarketTabs from '$lib/sales/MarketTabs.svelte';
	import { loadMarketReps } from '$lib/sales/people/market-reps';

	let { data } = $props();

	const caps = $derived<string[]>(data.me.sales_caps ?? []);
	const seeAll = $derived(caps.includes('sales.see_all'));
	const canMove = $derived(canAssign(data.me));
	const canSettings = $derived(caps.includes('sales.settings'));
	// "Find numbers and emails" spends Apollo credits: the people who may import.
	const canImport = $derived(caps.includes('sales.import'));
	const preview = $derived(!!data.me.preview_of);
	// The previous API has no views, no `f` and no bulk: the page then asks in the old parameters.
	const legacy = $derived(data.views === null);
	const today = () => repZone.today();
	// "India | International" for who sees both markets; the previous API cannot filter by it.
	const tabbed = $derived(!legacy && (data.me.sales_markets?.length ?? 0) > 1);
	let tab = $state<Market>('india');

	let adding = $state(false);
	// "Booked by me": the leads this rep booked, now with the sales manager. Read only.
	let booked = $state(false);
	const NO_BOOKED_MATCH = 'No booked lead matches these filters.';
	function toggleBooked() {
		booked = !booked;
		selected = [];
		allMatching = false;
	}
	let triesMax = $state<number | null>(null);
	let unsupported = $state<ReturnType<typeof toLegacyQuery>['unsupported']>([]);

	// Each SDR with their market ("Rina Rep · International"), for the bulk picker and the cell
	// (which lists the lead's market first).
	let marketReps = $state<MarketRep[]>([]);
	$effect(() => {
		if (canMove) void loadMarketReps().then((r) => (marketReps = r));
	});
	const plainOwners = $derived((data.choices.owner ?? []).filter((o) => !o.disabled));
	const repOptions = $derived(ownerOptions(plainOwners, marketReps));

	// ---- Columns -------------------------------------------------------------------------------
	// The snippets are declared in the markup below; read when the columns are first needed.
	const drawn = $derived<Record<string, Partial<ColumnDef<PersonRow>>>>({
		status: { cell: statusCell, editor: statusEditor },
		owner: { editor: ownerEditor },
		company: { editor: companyEditor },
		main_number: { editor: numbersEditor },
		follow_up: { editor: followUpEditor }
	});
	const columns = $derived(
		peopleColumns({
			canSeeAll: seeAll,
			canMove,
			editable: !preview,
			statuses: data.statuses,
			choices: data.choices,
			triesMax: () => triesMax,
			today
		// The previous server sorts by name only, whatever is asked: no other heading offers a sort.
		}).map((c) => ({ ...c, ...(drawn[c.id] ?? {}), ...(legacy && c.id !== 'name' ? { sortable: false } : {}), ...(tabbed && c.id === 'market' ? { filterable: false } : {}) }))
	);
	const base = $derived(builtIn('Standard', columns));
	const statusLabelOf = (r: PersonRow) => data.statuses.find((s) => s.code === r.status)?.label ?? r.status_label ?? r.status;
	/** Status as wide as the longest status on screen, not the longest the studio has (round 4, ui
	 *  no. 1: about 190 px for "New lead" while names were cut at 1366). */
	const contentMin = (id: string, items: PersonRow[], measure?: (text: string) => number) =>
		id === 'status' ? statusFitWidth(items.map(statusLabelOf), measure) : undefined;
	const viewport = usePhone();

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

	/** A stored view cleaned against the columns this person has; the number of things left out. */
	function opened(row: ViewRow | undefined): { view: View; dropped: number } {
		if (!row) return { view: copy(base), dropped: 0 };
		const doc = fromDocument(row.name, row.view);
		const r = clean(tabbed ? { ...doc, filters: withoutMarket(doc.filters) } : doc, columns);
		return { view: r.view, dropped: r.dropped.length + (row.dropped?.length ?? 0) };
	}

	/** Open a table address: its own sort and filters (also the old `?status=` ones) over the saved view. */
	function lookAt(params: URLSearchParams, startRow: ViewRow | undefined) {
		const start = opened(startRow);
		const said = addressSay(params, today(), seeAll);
		const say = tabbed && said.filters ? { ...said, filters: withoutMarket(said.filters) } : said;
		tab = tabFromAddress(params);
		const merged = merge(base, startRow ? start.view : null, say.sort === undefined && say.filters === undefined ? null : say);
		const r = clean(merged.view, columns, addressKeeper(say));
		currentId = startRow?.id ?? null;
		saved = copy(startRow ? start.view : base);
		view = copy(r.view);
		droppedCount = start.dropped + r.dropped.length;
		q = qText = searchOf(params);
		booked = !seeAll && params.get('booked_by_me') === 'true';
	}

	// First look: the address over the person's last view, over the team's start, over the built-in one.
	untrack(() => {
		const answer = data.views;
		stored = answer ? [...answer.views, ...answer.team] : [];
		teamStartId = answer?.team_start_id ?? null;
		const startRow = stored.find((v) => v.id === answer?.last_view_id) ?? stored.find((v) => v.id === answer?.team_start_id);
		lookAt(new URLSearchParams(listSearch()), startRow);
	});

	const changed = $derived(!sameView(view, saved));
	const items = $derived(stored.map(({ id, name, team, mine, can_edit, starts_here }) => ({ id, name, team, mine, can_edit, starts_here })));

	/** Ready-made starts: they open the built-in view with one filter on, so it shows as "changed" and can be kept. */
	function startWith(q: QuickView) {
		const next = quickView(copy(base), columns, q);
		if (!next) return;
		currentId = null;
		saved = copy(base);
		view = next;
		droppedCount = 0;
		void putLast(null);
	}
	const starters = QUICK_VIEWS.map((q) => ({ name: q.name, onpick: () => startWith(q) }));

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
			toast(e instanceof ViewFail ? e.message : 'That could not be done. Try again.', 'error');
		} finally {
			busy = false;
		}
	}
	function replace(row: ViewRow) {
		stored = stored.map((v) => (v.id === row.id ? row : v));
	}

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
	const onrename = (id: string, name: string) => guarded(async () => replace(await patchView(id, { name })));
	const ondelete = (id: string) =>
		guarded(async () => {
			await deleteView(id);
			stored = stored.filter((v) => v.id !== id);
			if (teamStartId === id) teamStartId = null;
			if (currentId === id) open(null);
		});
	const onshare = (id: string, team: boolean) => guarded(async () => replace(await patchView(id, { team })));
	const onstart = (id: string) =>
		guarded(async () => {
			const row = await patchView(id, { starts_here: true });
			stored = stored.map((v) => (v.id === row.id ? row : { ...v, starts_here: false }));
			teamStartId = id;
		});

	/** "Save as the team's default": the view as it is on screen becomes the one people start on. */
	async function makeTeamDefault() {
		const ok = await confirmAction({
			title: 'Make this the team’s default view?',
			body: 'Everyone who has not chosen another view will start here.',
			confirmLabel: 'Make default'
		});
		if (!ok) return;
		await guarded(async () => {
			const row = currentId ? stored.find((v) => v.id === currentId) : undefined;
			if (row?.team && row.can_edit) {
				await saveView(row.id, view);
				const started = await patchView(row.id, { starts_here: true });
				stored = stored.map((v) => (v.id === row.id ? started : { ...v, starts_here: false }));
				teamStartId = row.id;
				saved = copy(view);
				toast(`${row.name} is where the team starts.`);
				return;
			}
			const made = await createView(view.name || 'Standard', view, true);
			const shared = await patchView(made.id, { starts_here: true });
			stored = [...stored.map((v) => ({ ...v, starts_here: false })), shared];
			teamStartId = shared.id;
			// The view on screen is now the saved one: it is not "changed".
			currentId = shared.id;
			saved = copy(view);
			void putLast(shared.id);
			toast(`${shared.name} is now the team’s default view.`);
		});
	}

	// ---- Rows ----------------------------------------------------------------------------------
	const rows = new Rows<PersonRow>(async (query, cursor) => {
		let ask = query;
		if (legacy) {
			const m = toLegacyQuery(query, today());
			ask = m.query;
			unsupported = m.unsupported;
		}
		const p = new URLSearchParams(ask);
		p.set('limit', '100');
		if (cursor) p.set('cursor', cursor);
		const res = await api(fetch, `/api/sales/people?${p}`);
		if (!res.ok) throw await failOf(res);
		const answer = (await res.json()) as Page<PersonRow> & { tries_max?: number };
		if (answer.tries_max) triesMax = answer.tries_max;
		return answer;
	});
	const scoped = $derived(inTab(view, tabbed ? tab : null, 'people'));
	const queryOf = (v: Pick<View, 'sort' | 'filters'>, ...more: string[]) => [peopleQuery(v, q), booked ? 'booked_by_me=true' : '', ...more].filter(Boolean).join('&');
	const query = $derived(queryOf(scoped));
	$effect(() => void rows.reset(query));

	// The address follows the sort, the filters and the search, so a link can be sent; an address
	// that changes from outside (Find, the board's "late" link) is opened as a new look.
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

	/** "Clear search" of the empty state (round 5, 8.12: "Nobody matches that search." had no way
	 *  out): the box empties and keeps the focus. */
	let searchBox: HTMLInputElement | undefined = $state();
	function clearSearch() {
		clearTimeout(timer);
		q = qText = '';
		searchBox?.focus();
	}

	// A live hint (someone changed a person): read the pages on screen again, once things settle.
	onMount(() => {
		let wait: ReturnType<typeof setTimeout> | undefined;
		const off = onLive(['sales_today', 'sales_person'], () => {
			clearTimeout(wait);
			wait = setTimeout(() => void rows.refresh(), 600);
		});
		return () => (off(), clearTimeout(wait), clearTimeout(timer));
	});

	// ---- Editing -------------------------------------------------------------------------------
	/** The words of a Status that goes back (Undo): the code, and the day when the status needs one. */
	function statusBody(value: StatusValue, undo: boolean) {
		if (!undo) return value;
		const def = data.statuses.find((s) => s.code === value.code);
		return def?.needs_follow_up && value.follow_up_on
			? { code: value.code, follow_up_on: value.follow_up_on, follow_up_time: value.follow_up_time ?? null }
			: { code: value.code };
	}

	async function onedit(c: CellChange<PersonRow>): Promise<Partial<PersonRow> | void> {
		try {
			return await write(c);
		} catch (e) {
			// A person changed meanwhile: show the latest.
			if (e instanceof Error && /changed while you were looking/.test(e.message)) void rows.refresh();
			throw e;
		}
	}

	async function write(c: CellChange<PersonRow>): Promise<Partial<PersonRow> | void> {
		const { row, column, value } = c;
		switch (column.id) {
			case 'status':
				return postStatus(row, statusBody(value as StatusValue, c.undo));
			case 'owner': {
				// The existing move: the company and its people go together. Undo moves them back.
				await assignPerson(row, value ? String(value) : null, (question) => confirmAction({ title: question, confirmLabel: 'Give it' }));
				void rows.refresh();
				return;
			}
			case 'company': {
				const v = value as CompanyValue;
				return patchPerson(row, v === null ? { company_id: null } : v.id ? { company_id: v.id } : { company_name: v.name });
			}
			case 'follow_up':
				return patchPerson(row, nextActionPatch(value as FollowUpValue));
			case 'list':
				return patchPerson(row, { list_id: value ? String(value) : null });
			case 'country':
				return patchPerson(row, { country: value ? String(value) : '' });
			default: {
				const field = patchField(column);
				if (column.kind === 'yes_no') {
					if ((row as unknown as Record<string, unknown>)[field] === undefined) throw new Error('This cannot be changed yet: the server has not been updated.');
					return patchPerson(row, { [field]: value === true });
				}
				return patchPerson(row, { [field]: value == null ? '' : String(value).trim() });
			}
		}
	}

	// ---- Changing several people ---------------------------------------------------------------
	let selected = $state<string[]>([]);
	let allMatching = $state(false);
	// Another tab's rows are other leads: nothing stays ticked.
	$effect(() => {
		void tab;
		untrack(() => ((selected = []), (allMatching = false)));
	});
	const bulkCount = $derived(allMatching ? (rows.matching ?? selected.length) : selected.length);

	const bulkFields = $derived.by<BulkField[]>(() => {
		if (preview || booked) return [];
		const owner: BulkField[] = canMove
			? [
					{
						id: 'owner',
						label: 'Rep',
						actionLabel: 'Change rep',
						kind: 'choice',
						options: repOptions,
						emptyLabel: 'Nobody (unassigned)',
						describe: (v) => (v ? (repOptions.find((o) => o.value === v)?.label ?? 'the rep') : 'Nobody (unassigned)'),
						confirmText: ownerSentence
					}
				]
			: [];
		if (legacy) return owner;
		return [
			{ id: 'status', label: 'Status', actionLabel: 'Change status', kind: 'choice', editor: bulkStatus, describe: (v) => data.statuses.find((s) => s.code === (v as StatusValue).code)?.label ?? 'that status' },
			{ id: 'follow_up', label: 'Next action', actionLabel: 'Set next action day', kind: 'date', describe: (v) => (v ? rowDay(String(v), today()) : 'no date') },
			...owner,
			{ id: 'list', label: 'List', actionLabel: 'Move to a list', kind: 'choice', options: data.choices.list ?? [], emptyLabel: 'No list', describe: (v) => (v ? (data.choices.list?.find((o) => o.value === v)?.label ?? 'that list') : 'No list') }
		];
	});

	/** The ticked rows, for the bulk Status box; null when not all of them are loaded here. */
	function pickedRows(): PersonRow[] | null {
		if (allMatching) return null;
		const rowsPicked = rows.items.filter((r) => selected.includes(r.id));
		return rowsPicked.length === selected.length ? rowsPicked : null;
	}

	/** The last dry run found leads of the other market: "Change" then says so to the server. */
	let otherMarketAsked = false;

	/** "Moves 4 people to Rina": from a dry run of the same request, so the count is the server's. Only the people chosen move. */
	async function ownerSentence(count: number, value: unknown): Promise<ConfirmWords> {
		otherMarketAsked = false;
		const to = value ? (repOptions.find((o) => o.value === value)?.label ?? 'the rep') : null;
		if (legacy) return `${ownerMoveSentence(count, to)}. Move them?`;
		try {
			const res = await postJson(fetch, '/api/sales/people/bulk', {
				...bulkTarget(selected, allMatching, scoped, q),
				change: bulkChange('owner', value),
				dry_run: true
			});
			if (res.ok) {
				const d = (await res.json()) as { changed: number; other_market?: { message: string } | null };
				const title = `${ownerMoveSentence(d.changed, to)}. Move them?`;
				if (!d.other_market) return title;
				otherMarketAsked = true;
				return { title, note: { text: d.other_market.message, testid: 'other-market-question' }, confirmLabel: 'Give it' };
			}
		} catch {
			/* the plain sentence below */
		}
		return `${ownerMoveSentence(count, to)}. Move them?`;
	}

	async function applyBulk(field: BulkField, value: unknown): Promise<BulkResult> {
		if (legacy) {
			// The previous server: only "Move to…" by ticked people (the existing move).
			if (allMatching) throw new Error('Tick the people to move; "all matching" needs the updated server.');
			const res = await postJson(fetch, '/api/sales/assign', { person_ids: selected, company_ids: [], to: value ? String(value) : null });
			if (!res.ok) throw new Error(refusalSentence(await res.json().catch(() => null)));
			const n = selected.length;
			selected = [];
			void rows.refresh();
			return { changed: n, requested: n };
		}
		const res = await postJson(fetch, '/api/sales/people/bulk', {
			...bulkTarget(selected, allMatching, scoped, q),
			change: bulkChange(field.id, value, field.id === 'owner' && otherMarketAsked)
		});
		const body = await res.json().catch(() => null);
		if (!res.ok) throw new Error(refusalSentence(body));
		selected = [];
		allMatching = false;
		void rows.refresh();
		return body as BulkResult;
	}

	async function undoBulk(result: BulkResult) {
		if (!result.undo_id) return;
		try {
			const res = await postJson(fetch, `/api/sales/people/bulk/${result.undo_id}/undo`, {});
			const body = await res.json().catch(() => null);
			if (!res.ok) return toast(refusalSentence(body), 'error');
			const n = (body as { restored?: number } | null)?.restored ?? result.changed;
			toast(`Put back ${n} ${n === 1 ? 'lead' : 'leads'}.`);
		} catch {
			toast('We could not reach the server. Check your connection and try again.', 'error');
		}
		void rows.refresh();
	}

	// ---- The "..." menu ------------------------------------------------------------------------
	function download() {
		if ((rows.matching ?? 0) > 50000) {
			toast('That is more than 50,000 rows. Narrow the filter first, then try again.', 'error');
			return;
		}
		const a = document.createElement('a');
		a.href = exportHref(scoped, q);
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
	const note = $derived(legacy ? legacyNote(unsupported) : '');
</script>

<svelte:head><title>Leads · Sales</title></svelte:head>

{#snippet statusCell(c: CellContext<PersonRow>)}
	<StatusCell row={c.row} statuses={data.statuses} today={today()} />
{/snippet}
{#snippet statusEditor(c: EditorContext<PersonRow>)}
	<StatusCell row={c.row} statuses={data.statuses} lostReasons={data.lostReasons} today={today()} editor={{ save: c.save, cancel: c.cancel }} />
{/snippet}
{#snippet ownerEditor(c: EditorContext<PersonRow>)}
	<OwnerCell row={c.row} options={plainOwners} reps={marketReps} editor={{ save: c.save, cancel: c.cancel }} />
{/snippet}
{#snippet companyEditor(c: EditorContext<PersonRow>)}
	<CompanyCell row={c.row} canSeeAll={seeAll} editor={{ save: c.save, cancel: c.cancel }} />
{/snippet}
{#snippet numbersEditor(c: EditorContext<PersonRow>)}
	<NumbersCell row={c.row} onchanged={(main) => rows.patch(c.row.id, { main_phone: main })} editor={{ cancel: c.cancel }} />
{/snippet}
{#snippet followUpEditor(c: EditorContext<PersonRow>)}
	<FollowUpCell row={c.row} today={today()} editor={{ save: c.save, cancel: c.cancel }} />
{/snippet}
{#snippet bulkStatus(h: { done: (value: unknown) => void; cancel: () => void })}
	<BulkStatusPicker statuses={data.statuses} picked={pickedRows()} lostReasons={data.lostReasons} today={today()} done={h.done} cancel={h.cancel} />
{/snippet}
{#snippet phoneRow(row: PersonRow)}
	<PhoneRow {row} statusLabel={data.statuses.find((s) => s.code === row.status)?.label ?? row.status_label ?? row.status} today={today()} owner={seeAll ? ownerText(row) : ''} />
{/snippet}

{#snippet marketTabs()}
	<MarketTabs value={tab} table="people" query={queryOf({ sort: null, filters: view.filters })} matching={rows.ready ? rows.matching : null} onpick={(to) => (tab = to)} />
{/snippet}

<PageHeader title="Leads" meta={rows.ready && view.filters.length === 0 ? countText(rows, 'leads', 'lead', !!q.trim()) : ''} status={tabbed ? marketTabs : undefined}>
	{#snippet side()}
		<button type="button" class="btn" onclick={() => (adding = true)} data-testid="add-person">Add lead</button>
	{/snippet}
</PageHeader>

{#if booked}<p class="note booked" role="status">Leads you booked. You can open and read them, not change or call them.</p>{/if}

<DataTable
	rowNoun="lead"
	{columns}
	{view}
	onviewchange={(v) => (view = v)}
	{rows}
	{contentMin}
	label="Leads"
	noun="leads"
	singular="lead"
	rowHref={(r) => `/sales/people/${r.id}`}
	selectable={bulkFields.length > 0}
	bind:selected
	bind:allMatching
	editable={!preview && !booked}
	{onedit}
	{phoneRow}
	{menu}
	{toolbar}
	phoneFilters={!seeAll && !legacy ? bookedFilter : undefined}
	phoneFiltersOn={booked ? 1 : 0}
	viewbar={changed ? viewbar : undefined}
	empty={emptyState}
	filteredLine={booked ? NO_BOOKED_MATCH : undefined}
>
</DataTable>

{#snippet emptyState()}
	{#if q.trim()}
		<EmptyState line={booked ? NO_BOOKED_MATCH : 'Nobody matches that search.'} action={{ label: 'Clear search', onclick: clearSearch, testid: 'clear-search' }} />
	{:else}
		<EmptyState line={booked ? 'No lead you booked yet.' : tabbed ? `No ${marketLabel(tab)} leads yet.` : 'No leads yet.'} />
	{/if}
{/snippet}

{#snippet toolbar()}
	<!-- The search first, as on Companies (UI round 2, small no. 48). While nothing matches, the
	     empty state's "Clear search" is the one way to empty it: the box's own × goes (round 6, 8.8:
	     the two did the same thing side by side). -->
	<label class="search" class:nomatch={rows.ready && rows.items.length === 0 && !!q.trim() && view.filters.length === 0}>
		<span class="sr-only">Search leads</span>
		<!-- Short on a phone, where the box shares its row with the menu (round 5, 8.12: "…numbe"). -->
		<input type="search" class="input" placeholder={viewport.phone ? 'Search leads' : 'Name, company, email, number'} maxlength="100" bind:value={qText} bind:this={searchBox} oninput={typing} data-testid="people-search" />
	</label>
	{#if !seeAll && !legacy}
		<button type="button" class="btn quiet choice booked-by-me" aria-pressed={booked} onclick={toggleBooked} data-testid="booked-by-me">Booked by me</button>
	{/if}
	{#if !legacy}
		<ViewSwitcher
			views={items}
			{currentId}
			builtInName="Standard"
			{changed}
			canShare={canSettings && !preview}
			{droppedCount}
			{busy}
			actions="elsewhere"
			{starters}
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
<!-- A phone: "Booked by me" is in the Filters panel, not on a toolbar row of its own (round 3, ui no. 1). -->
{#snippet bookedFilter(f: { close: () => void })}
	<button type="button" class="btn quiet choice" aria-pressed={booked} onclick={() => (toggleBooked(), f.close())} data-testid="booked-by-me-phone">Booked by me</button>
{/snippet}
{#snippet viewbar()}
	<ViewChanged current={items.find((v) => v.id === currentId)} canShare={canSettings && !preview} {busy} {onsave} ondiscard={() => (view = copy(saved))} {onsaveas} />
{/snippet}
{#snippet menu()}
	{#if menuItems.length}<OverflowMenu label="More for Leads" items={menuItems} testid="people-menu" />{/if}
{/snippet}

{#if note}<p class="note" role="status" data-testid="legacy-note">{note}</p>{/if}

<!-- A greyed "Find numbers and emails" and its lines on Apollo made the bar three rows tall on a
     small laptop (and four on a phone): it is left out while Apollo is not set up; Settings › Setup
     says how. When that cannot be told (`null`) the button stays. -->

<BulkBar
	count={bulkCount}
	matching={rows.matching}
	{allMatching}
	fields={bulkFields}
	noun="leads"
	onselectall={() => (allMatching = true)}
	onclear={() => ((selected = []), (allMatching = false))}
	onapply={applyBulk}
	onundo={undoBulk}
	extra={canImport && !preview && !legacy && !allMatching && data.apolloSetUp !== false ? apolloFetch : undefined}
/>
{#snippet apolloFetch()}
	<ApolloFetchButton target={{ person_ids: selected }} onstarted={() => ((selected = []), void rows.refresh())} />
{/snippet}

<PersonForm bind:open={adding} onsaved={(id) => { toast('Lead added'); void goto(`/sales/people/${id}`); }} />

<style>
	.search {
		flex: 1 1 16rem;
		min-width: 14rem;
		max-width: 28rem;
	}
	.search input {
		width: 100%;
	}
	.nomatch input::-webkit-search-cancel-button {
		display: none;
	}
	/* A phone (UI round 2, no. 12): the search has the first row (the table puts it there), View,
	   Filters, Sort and Select the next; "Booked by me" is in the Filters panel (round 3, ui no. 1). */
	@media (max-width: 767px) {
		.search {
			min-width: 0;
		}
		.booked-by-me {
			display: none;
		}
	}
	.note {
		margin: 0;
		color: var(--text-2);
	}
	.booked {
		margin-bottom: var(--space-3);
	}
</style>
