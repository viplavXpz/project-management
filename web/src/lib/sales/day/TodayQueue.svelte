<script lang="ts">
	/**
	 * Today as one table (sales tables, Lane E): the rows in Today's own order under group rows
	 * (Replied, Priority, Timed call-backs, Try again, New leads, Done today), the People columns and
	 * filters, and the Call button last, outside the view. Each name has the reason it is listed
	 * under it, small and muted ("2 days late", "try 2 of 5"), and Status stands where Why now
	 * stood (the owner's rule C, 23 Dec 2026). There is no sort: the order is what tells a rep who
	 * to call next. A row whose status or date is changed here stays in place, marked "updated",
	 * until Today is next read. Every name and Call link opens the lead in the calling layout
	 * (`?queue=today`), and that layout reads Today again WITHOUT these filters: a filter here never
	 * changes who "Save and next" goes to.
	 *
	 * Phone (under 768 px): the rows of before: two short lines (the name with its status, then the
	 * detail), a round 44 px Call at the right.
	 */
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import { untrack, type Snippet } from 'svelte';
	import { SvelteSet } from 'svelte/reactivity';
	import { page } from '$app/state';
	import { listSearch } from '$lib/ui/table/address';
	import { replaceState } from '$app/navigation';
	import { api } from '$lib/api/client';
	import ActionButton from '$lib/ui/ActionButton.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { wrapUp } from '$lib/sales/wrapup.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { MAIL, MESSAGE, PHONE } from '$lib/ui/icons';
	import DataTable, { type CellChange } from '$lib/ui/table/DataTable.svelte';
	import ViewSwitcher from '$lib/ui/table/ViewSwitcher.svelte';
	import { Rows, type Page } from '$lib/ui/table/rows.svelte';
	import { filterToken, type View } from '$lib/ui/table/view';
	import type { ViewsAnswer } from '$lib/sales/people/table/views-api';
	import { canAssign } from '$lib/sales/people/assign';
	import CompanyCell from '$lib/sales/people/table/CompanyCell.svelte';
	import FollowUpCell from '$lib/sales/people/table/FollowUpCell.svelte';
	import NumbersCell from '$lib/sales/people/table/NumbersCell.svelte';
	import OwnerCell from '$lib/sales/people/table/OwnerCell.svelte';
	import { loadMarketReps } from '$lib/sales/people/market-reps';
	import type { MarketRep } from '$lib/sales/market';
	import StatusCell from '$lib/sales/people/table/StatusCell.svelte';
	import LeadStatus from '$lib/sales/people/table/LeadStatus.svelte';
	import { assignPerson, patchPerson, postStatus } from '$lib/sales/people/table/api';
	import { type Choices, type CompanyValue, type FollowUpValue, type PersonRow, type StatusValue, nextActionPatch, patchField } from '$lib/sales/people/table/columns';
	import type { StatusDef } from '$lib/sales/people/types';
	import type { CellContext, ColumnDef, EditorContext } from '$lib/ui/table/columns';
	import { repZone } from '$lib/sales/rep-zone';
	import { localTime } from '$lib/sales/people/local-time';
	import { queueHref } from './calling-queue';
	import { atNow, isHeld, ready, rowDate, rowDetail, todayStatus, type At } from './today';
	import { actionHref } from './calling-queue';
	import { nextActionText, speaksForItself } from '../people/next-action';
	import { reasonLine, todayColumns } from './table/columns';
	import { NOT_YET_LINE, WHOLE_LIST_LINE, filtersTaken, mergeRows, moreNotes, rowsOf, todayQuery, type TodayRow } from './table/rows';
	import { TodayViews } from './table/views.svelte';
	import type { Today } from './types';

	let { head, actions, today, at: clock = null, zone, readonly = false, preview = false, statuses = [], lostReasons = [], choices = {}, canShare = false, me, views: saved = null }: {
		/** Today's header, the first things on the table's toolbar row (one line, 29 Dec). */
		head?: Snippet;
		/** The header's button, the last thing on that row. */
		actions?: Snippet;
		today: Today;
		/** Now, as Today's page keeps it (it moves once a minute and when the tab comes back): which
		 *  rows are held follows it. Missing: the clock when drawn. */
		at?: At | null;
		/** The rep's time zone, to show another time only when it differs from the rep's clock. */
		zone: string;
		/** The sales lead looking at a rep's day: no links, no Call, no edits, no saved views. */
		readonly?: boolean;
		/** A preview of someone: nothing is edited or saved, and the views are not read. */
		preview?: boolean;
		statuses?: StatusDef[];
		lostReasons?: string[];
		/** The values of the choice columns (owner and booked by only for who sees every owner). */
		choices?: Choices;
		/** The person (their rights decide the Owner and Booked by columns and who may move leads). */
		me: { sales_caps?: string[] } & Record<string, unknown>;
		/** The saved views, read by the page's load; null: none (a preview, a look at a rep's day, an older API). */
		views?: ViewsAnswer | null;
		/** The right to share a view with the team. */
		canShare?: boolean;
	} = $props();

	const repId = $derived(readonly ? today.rep_id : null);
	const editable = $derived(!readonly && !preview);
	// Looking at a rep's day, a name opens the lead's own page, not the rep's calling queue.
	const leadHref = (id: string) => (readonly ? `/sales/people/${id}` : queueHref(id));
	let triesMax = $state<number | null>(null);
	let filtered = $state<boolean | null>(null);
	let notes = $state<string[]>([]);

	const caps = $derived<string[]>(me.sales_caps ?? []);
	const seeAll = $derived(caps.includes('sales.see_all'));
	const ctx = $derived({
		canSeeAll: seeAll,
		canMove: canAssign(me as never),
		editable,
		statuses,
		choices,
		triesMax: () => triesMax,
		today: () => repZone.today()
	});
	const plain = untrack(() => todayColumns(ctx, () => localTime(zone)));
	// The cells People draws for Status, Owner, Company, Numbers and Next action. The name takes the
	// table's spare width, not Company: the line under the name (why the lead is listed) was cut
	// while Company had room (round 3, ui #73).
	const drawn = $derived<Record<string, Partial<ColumnDef<TodayRow>>>>({
		name: { cell: nameCell, grow: true },
		status: { cell: statusCell, editor: statusEditor },
		owner: { editor: ownerEditor },
		company: { editor: companyEditor, grow: false },
		main_number: { editor: numbersEditor },
		follow_up: { editor: followUpEditor }
	});
	const columns = $derived(todayColumns(ctx, () => localTime(zone)).map((c) => ({ ...c, ...(drawn[c.id] ?? {}) })));
	const repOptions = $derived((choices.owner ?? []).filter((o) => !o.disabled));
	// The SDRs' markets, for the Owner cell's labels (only who may move leads edits it).
	let marketReps = $state<MarketRep[]>([]);
	$effect(() => {
		if (editable && ctx.canMove) void loadMarketReps().then((r) => (marketReps = r));
	});
	const views = new TodayViews(plain);
	// Nobody to list and no filter on: no table controls over the sentence (29 Dec).
	const bare = $derived(today.sections.every((s) => s.items.length === 0) && views.view.filters.length === 0);

	// ---- The rows: Today's own answer, or the answer to the filters -----------------------------
	const updated = new SvelteSet<string>();
	let keepPlaces = false;
	const sum = (n: (number | undefined)[]) => n.reduce<number>((a, b) => a + (b ?? 0), 0);

	const rows = new Rows<TodayRow>(async (query): Promise<Page<TodayRow>> => {
		const withFilters = query.includes('f=');
		let t: Today & { filtered?: boolean | null; tries_max?: number | null };
		if (!withFilters) t = today;
		else {
			const res = await api(fetch, `/api/sales/today?${query}`);
			if (!res.ok) {
				let message = 'Today could not be read. Try again.';
				try {
					const b = (await res.json()) as { message?: string };
					if (b.message) message = b.message;
				} catch {
					// Keep the plain sentence.
				}
				throw Object.assign(new Error(message), { status: res.status });
			}
			t = await res.json();
		}
		filtered = withFilters ? (t.filtered ?? null) : null;
		triesMax = t.tries_max ?? null;
		notes = moreNotes(t.sections);
		let items = rowsOf(t);
		if (keepPlaces && rows.items.length) items = mergeRows(rows.items, items, updated);
		// A person is shown once (in their section), so Done today counts the rows it has.
		const nDone = items.filter((r) => r.done).length;
		const known = t.sections.every((s) => (s as { all?: number }).all != null);
		const total = known ? sum(t.sections.map((s) => (s as { all?: number }).all)) + nDone : null;
		return { items, next_cursor: null, total, matching: sum(t.sections.map((s) => s.total)) + nDone };
	});

	const query = $derived(todayQuery(views.view, repId));
	$effect(() => {
		const q = query;
		untrack(() => {
			updated.clear();
			void rows.reset(q);
		});
	});
	// Today read again (a live hint, a saved call): rows changed here keep their places.
	let seen = untrack(() => today);
	$effect(() => {
		const t = today;
		untrack(() => {
			if (t === seen) return;
			seen = t;
			// Read again in place: the rows stay on screen, the changed ones where they were.
			if (!rows.ready) return void rows.reset(query, true);
			keepPlaces = updated.size > 0;
			void rows.refresh().finally(() => (keepPlaces = false));
		});
	});

	// The views: a link's filters over the view last used.
	// Only once, and again only when the saved views themselves change: a live reload of Today never
	// resets the view the rep is looking at.
	let openedWith: string | null = null;
	$effect(() => {
		const answer = saved;
		const json = JSON.stringify(answer);
		untrack(() => {
			if (openedWith === json) return;
			openedWith = json;
			views.open(new URLSearchParams(listSearch()), answer);
		});
	});

	function onviewchange(v: View) {
		views.view = v;
		writeAddress(v);
	}
	function writeAddress(v: View) {
		const url = new URL(location.href);
		url.searchParams.delete('f');
		for (const f of v.filters) url.searchParams.append('f', filterToken(f));
		replaceState(url, {});
	}

	// ---- Editing a cell ------------------------------------------------------------------------
	// The same calls as the People table (a cell can do nothing the lead's page cannot).
	function statusBody(value: StatusValue, undo: boolean) {
		if (!undo) return value;
		const def = statuses.find((s) => s.code === value.code);
		return def?.needs_follow_up && value.follow_up_on
			? { code: value.code, follow_up_on: value.follow_up_on, follow_up_time: value.follow_up_time ?? null }
			: { code: value.code };
	}

	async function onedit(c: CellChange<TodayRow>): Promise<Partial<TodayRow>> {
		const row = c.row as unknown as PersonRow;
		const { column, value } = c;
		let out: Partial<PersonRow> | void = undefined;
		switch (column.id) {
			case 'status':
				out = await postStatus(row, statusBody(value as StatusValue, c.undo));
				break;
			case 'owner':
				// The row stays where it is (the cell has already shown the new owner), marked "updated".
				await assignPerson(row, value ? String(value) : null, (question) => confirmAction({ title: question, confirmLabel: 'Give it' }));
				break;
			case 'company': {
				const v = value as CompanyValue;
				out = await patchPerson(row, v === null ? { company_id: null } : v.id ? { company_id: v.id } : { company_name: v.name });
				break;
			}
			case 'follow_up':
				out = await patchPerson(row, nextActionPatch(value as FollowUpValue));
				break;
			case 'list':
				out = await patchPerson(row, { list_id: value ? String(value) : null });
				break;
			case 'country':
				out = await patchPerson(row, { country: value ? String(value) : '' });
				break;
			default: {
				const field = patchField(column);
				if (column.kind === 'yes_no') {
					if ((row as unknown as Record<string, unknown>)[field] === undefined) throw new Error('This cannot be changed yet: the server has not been updated.');
					out = await patchPerson(row, { [field]: value === true });
				} else out = await patchPerson(row, { [field]: value == null ? '' : String(value).trim() });
			}
		}
		updated.add(c.row.id);
		return (out ?? {}) as Partial<TodayRow>;
	}

	// ---- Phone rows ----------------------------------------------------------------------------
	const firstIn = $derived.by(() => {
		const out = new Set<string>();
		let last = '';
		for (const r of rows.items) {
			if (r.section.key !== last) out.add(r.id);
			last = r.section.key;
		}
		return out;
	});
	// Held back for the lead's calling hours (a Call only, until its `calls_from` passes): muted,
	// its reason says from when. Today is read again when the first one wakes up (the page).
	const held = (r: TodayRow) => !r.done && isHeld(r, clock ?? atNow(repZone.today()));
	// The lead "Start calling" opens: the first row not done, not worked for now and not held, one
	// rule with "Open first lead" (screen review 07; round 7, 2.6).
	const nextUp = $derived(
		readonly ? null : (rows.items.find((r) => ready(r as TodayRow & { worked?: boolean | null }, clock ?? atNow(repZone.today())))?.id ?? null)
	);
	const waiting = $derived(wrapUp.pending);
	// An Email or WhatsApp action, or one waiting for something, leads the row's words (CRM
	// feedback, 14 Dec).
	const nextOf = (r: TodayRow) =>
		speaksForItself({ follow_up_on: r.follow_up_on ?? null, follow_up_action: r.follow_up_action, waiting_for: r.waiting_for })
			? nextActionText({ follow_up_on: r.follow_up_on ?? null, follow_up_time: r.follow_up_time, follow_up_action: r.follow_up_action, waiting_for: r.waiting_for })
			: '';
	const detailOf = (r: TodayRow) =>
		r.done ? [r.company_name, r.reason].filter(Boolean).join(' · ') : [nextOf(r), rowDetail(r, zone)].filter(Boolean).join(' · ');
	const act = (r: TodayRow) => actionHref(r, repZone.today());
	// The status as Today says it: the studio's name, "New lead" for a lead nobody has qualified.
	const statusOf = (r: TodayRow) => todayStatus(r.status, statuses.find((s) => s.code === r.status)?.label ?? (r.status_label || r.status));
	const isNew = (r: TodayRow) => r.status === 'FU' || r.status === 'UNKNOWN';
	/** The mark beside a row's name: "updated" after an edit here, else "Next up". */
	const noteOf = (r: TodayRow) => (updated.has(r.id) ? 'updated' : r.id === nextUp ? 'Next up' : null);
	/** The reason under a name, short where the name cell is narrow: "WhatsApp reply, just now" for
	 *  "Replied on WhatsApp just now" (round 5, 8.12: "now" fell to a line of its own at 1366). The
	 *  whole reason stays in the tooltip. */
	const shortWhy = (why: string) =>
		why.replace(/^Replied (on WhatsApp|by email) (.+?)(?= · |$)/, (_, by: string, when: string) => `${by === 'by email' ? 'Email' : 'WhatsApp'} reply, ${when}`);
	/** The phone's round button shows what the laptop's button says (UI audit, 23 Dec). */
	const iconOf = (label: string) => (label === 'WhatsApp' ? MESSAGE : label === 'Email' ? MAIL : PHONE);
</script>

{#snippet nameCell(c: CellContext<TodayRow>)}
	{@const why = reasonLine(c.row)}
	{@const mark = noteOf(c.row)}
	<span class="nm">
		<!-- "Next up" or "updated" on the name's own line, never beside both lines: the reason under the
		     name keeps the cell's whole width (UI audit, 23 Dec). -->
		<span class="nm-top">
			<a class="nm-who" href={leadHref(c.row.id)} tabindex="-1" title={c.row.name}>{c.row.name}</a>
			{#if mark}<span class="mark">{mark}</span>{/if}
		</span>
		{#if why}<span class="nm-why" title={why} data-testid="row-reason">{shortWhy(why)}</span>{/if}
	</span>
{/snippet}

{#snippet statusCell(c: CellContext<TodayRow>)}
	{#if isNew(c.row)}<LeadStatus label="New lead" />{:else}<StatusCell row={c.row as unknown as PersonRow} {statuses} today={repZone.today()} />{/if}
{/snippet}
{#snippet statusEditor(c: EditorContext<TodayRow>)}
	<StatusCell row={c.row as unknown as PersonRow} {statuses} {lostReasons} today={repZone.today()} editor={{ save: c.save, cancel: c.cancel }} />
{/snippet}
{#snippet ownerEditor(c: EditorContext<TodayRow>)}
	<OwnerCell row={c.row as unknown as PersonRow} options={repOptions} reps={marketReps} editor={{ save: c.save, cancel: c.cancel }} />
{/snippet}
{#snippet companyEditor(c: EditorContext<TodayRow>)}
	<CompanyCell row={c.row as unknown as PersonRow} canSeeAll={seeAll} editor={{ save: c.save, cancel: c.cancel }} />
{/snippet}
{#snippet numbersEditor(c: EditorContext<TodayRow>)}
	<NumbersCell row={c.row as unknown as PersonRow} onchanged={(main) => rows.patch(c.row.id, { main_phone: main } as Partial<TodayRow>)} editor={{ cancel: c.cancel }} />
{/snippet}
{#snippet followUpEditor(c: EditorContext<TodayRow>)}
	<FollowUpCell row={c.row as unknown as PersonRow} today={repZone.today()} editor={{ save: c.save, cancel: c.cancel }} />
{/snippet}

{#snippet call(r: TodayRow)}
	{#if !readonly && !r.done && waiting && waiting.personId !== r.id}
		<!-- One line, one 44 px row: the reason is said once, in the banner above the table. -->
		<button type="button" class="btn quiet small" aria-disabled="true" aria-describedby="outcome-waiting" aria-label={`Call ${r.name}`} data-testid="row-call">Call</button>
	{:else if !readonly && !r.done}
		<a class="btn quiet small" href={act(r).href} aria-label={`${act(r).label} ${r.name}`} data-testid="row-call">{act(r).label}</a>
	{/if}
{/snippet}

{#snippet phoneRow(r: TodayRow)}
	{#if firstIn.has(r.id)}<h2 class="heading">{r.section.label}</h2>{/if}
	<div class="prow" class:held={held(r)} data-held={held(r) ? 'true' : undefined} data-testid={r.inside_hours ? 'today-row' : 'today-row-outside'}>
		<div class="line1">
			<a class="who" href={leadHref(r.id)}>{r.name}</a>
			<span class="pstatus" data-testid="row-status"><LeadStatus label={statusOf(r)} /></span>
		</div>
		<!-- The detail, up to two lines, and the day at its right (UI round 2, nos. 4 and 5: the day
		     floated alone between the name and the company when the status filled the name line). -->
		<div class="line2">
			<span class="detail">{detailOf(r)}</span>
			{#if !r.done && rowDate(r.reason)}<span class="when">{rowDate(r.reason)}</span>{/if}
		</div>
		{#if !readonly && !r.done && !(waiting && waiting.personId !== r.id)}
			<a class="round" href={act(r).href} aria-label={`${act(r).label} ${r.name}`} data-action={act(r).label} data-testid="row-call"><Icon path={iconOf(act(r).label)} /></a>
		{/if}
	</div>
{/snippet}

<div class="today" class:bare data-testid="today-list">
	<DataTable
		rowNoun="lead"
		{columns}
		view={views.view}
		{onviewchange}
		{rows}
		label="Today"
		noun="leads"
		singular="lead"
		rowHref={(r) => leadHref(r.id)}
		rowHeld={held}
		selectable={false}
		sortable={false}
		{editable}
		{onedit}
		sectionOf={(r) => ({ key: r.section.key, label: `${r.section.label} ${r.section.total ?? ''}`.trim() })}
		rowActions={readonly ? undefined : call}
		actionsWidth={readonly ? 0 : 128}
		rowHeight={56}
		{phoneRow}
	>
		{#snippet empty()}<EmptyState testid="today-empty" line="Nobody is waiting. New leads arrive here as they are given to you." />{/snippet}
		{#snippet toolbar()}
			{@render head?.()}
			{#if saved !== null && !bare}
				<ViewSwitcher
					views={views.items}
					currentId={views.currentId}
					builtInName="Today"
					changed={views.changed}
					{canShare}
					droppedCount={views.droppedCount}
					busy={views.busy}
					onpick={async (id) => (await views.pick(id), writeAddress(views.view))}
					onsave={() => void views.save()}
					ondiscard={() => (views.discard(), writeAddress(views.view))}
					onsaveas={async (name) => (await views.saveAs(name), writeAddress(views.view))}
					onrename={(id, name) => void views.rename(id, name)}
					ondelete={async (id) => (await views.remove(id), writeAddress(views.view))}
					onshare={(id, team) => void views.share(id, team)}
					onstart={(id) => void views.startHere(id)}
				/>
			{/if}
		{/snippet}
		{#snippet menu()}
			{@render actions?.()}
			{#if views.view.filters.length > 0}
				<p class="whole" role="note" data-testid="whole-list-note">
					{WHOLE_LIST_LINE}
					{#if !filtersTaken({ filtered }, views.view.filters.length) && rows.ready}{NOT_YET_LINE}{/if}
				</p>
			{/if}
		{/snippet}
	</DataTable>

	{#each notes as n (n)}<p class="more">{n}</p>{/each}
</div>

<style>
	/* The header is the table's toolbar row (29 Dec). The keys line goes: the column headings and
	   the grid's description still say the keys. */
	.today :global([data-testid='keys-hint']) {
		display: none;
	}
	/* A laptop: a little less air, so the header stays one line. "View:" is still read out. */
	@media (min-width: 768px) and (max-width: 1439.98px) {
		.today :global([data-testid='data-table'] > div:first-child) {
			gap: var(--space-2);
		}
		.today :global([data-testid='view-switcher']),
		.today :global([data-testid='filters-button']),
		.today :global([data-testid='columns-button']) {
			padding-inline: var(--space-3);
		}
		.today :global([data-testid='view-switcher'] .vlabel) {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip-path: inset(50%);
			white-space: nowrap;
		}
	}
	.bare :global([data-testid='filters-button']),
	.bare :global([data-testid='columns-button']) {
		display: none;
	}
	.whole {
		order: 1;
		flex-basis: 100%;
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.more {
		margin: var(--space-2) 0 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	/* The phone's rows: the name and its date, the detail under it, a round 44 px Call at the right. */
	.heading {
		margin: var(--space-3) 0 var(--space-1);
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.prow {
		position: relative;
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		grid-template-areas: 'one call' 'two call';
		gap: var(--space-1) var(--space-3);
		align-items: center;
		min-height: 56px;
		padding-block: var(--space-2);
		border-bottom: 1px solid var(--border);
	}
	.prow.held .who {
		color: var(--text-2);
	}
	/* The name and its status beside it on one line. A status too long to stand beside the name
	   takes a line of its own, whole (UI audit, 23 Dec: "Discovery call d…"). The date is on the
	   detail's line. */
	.line1 {
		grid-area: one;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-2);
		min-width: 0;
	}
	.who {
		flex: 0 1 auto;
		min-width: 3em;
		overflow: hidden;
		white-space: nowrap;
		text-overflow: ellipsis;
		font: var(--t-strong);
		color: var(--text-strong);
		text-decoration: none;
	}
	/* A long status goes to a line of its own rather than being cut ("Discovery call d…"). */
	.pstatus {
		display: inline-flex;
		flex: 0 1 auto;
		min-width: 0;
		max-width: 100%;
	}
	/* The table's name cell: the name (the link), and under it why the lead is listed, small and
	   muted. The name is one line, cut with "…"; the reason wraps to a second line before it is cut
	   (round 4, ui #7: "Replied on WhatsApp just now" was cut at 1366 while Company had room). The
	   whole is in the tooltip. */
	.nm {
		display: grid;
		gap: 0;
		min-width: 0;
		flex: 1 1 auto;
	}
	.nm-top {
		display: flex;
		align-items: baseline;
		gap: var(--space-2);
		min-width: 0;
	}
	.nm-who,
	.nm-why {
		min-width: 0;
		overflow: hidden;
		white-space: nowrap;
		text-overflow: ellipsis;
	}
	.mark {
		flex: none;
		font: var(--t-tiny);
		font-weight: 400;
		color: var(--text-2);
	}
	.nm-who {
		color: var(--text-strong);
		text-decoration: none;
	}
	a.nm-who:hover {
		text-decoration: underline;
	}
	.nm-why {
		font: var(--t-tiny);
		font-weight: 400;
		color: var(--text-2);
		/* Two lines in the 56 px row: 22 + 2 x 16. */
		display: -webkit-box;
		-webkit-box-orient: vertical;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		white-space: normal;
		overflow-wrap: anywhere;
	}
	/* A short window has 44 px rows: one line under the name. */
	@media (max-height: 800px) and (min-width: 768px) {
		.nm-why {
			-webkit-line-clamp: 1;
			line-clamp: 1;
		}
	}
	/* The whole row opens the lead; the Call button lies above it. */
	a.who::after {
		content: '';
		position: absolute;
		inset: 0;
	}
	.when {
		flex: none;
		margin-left: auto;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
		white-space: nowrap;
	}
	/* The key fact first ("Outside working hours, …", "Replied on WhatsApp …"), on up to two lines
	   (UI round 2, no. 4: one line cut it), the day at the right of its first line. */
	.line2 {
		grid-area: two;
		display: flex;
		align-items: baseline;
		gap: var(--space-2);
		min-width: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.detail {
		flex: 1 1 auto;
		min-width: 0;
		display: -webkit-box;
		-webkit-box-orient: vertical;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		overflow: hidden;
		overflow-wrap: anywhere;
	}
	@media (max-width: 767px) {
		.prow {
			min-height: 64px;
		}
	}
	.round {
		grid-area: call;
		position: relative;
		z-index: 1;
		display: inline-grid;
		place-items: center;
		width: var(--hit);
		height: var(--hit);
		border: 1px solid var(--control-line);
		border-radius: 50%;
		color: var(--text-strong);
	}
</style>
