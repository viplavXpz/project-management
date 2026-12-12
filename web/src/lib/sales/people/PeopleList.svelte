<script lang="ts">
	/**
	 * The People list (design §7): search, filters, boxed rows, "Show more". Owner: lane A.
	 * The first page comes from the page's load; the rest is fetched as asked, 50 at a time.
	 */
	import { goto } from '$app/navigation';
	import { api } from '$lib/api/client';
	import { istToday, rowDay } from '$lib/format';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import Select from '$lib/ui/Select.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { invalidate } from '$app/navigation';
	import { sdrText } from '../followups';
	import { ownerText } from './assign';
	import { STAGES, activeCount, countryOptions, filteredNote, toApiQuery, toQuery, type PeopleFilters } from './filters';
	import MoveDialog from './MoveDialog.svelte';
	import type { PersonItem, PersonPage, StatusDef } from './types';

	let { page, filters, statuses, canSeeAll, canMove = false, countries }: {
		page: PersonPage;
		filters: PeopleFilters;
		statuses: StatusDef[];
		canSeeAll: boolean;
		/** The sales lead: select rows and move them to a rep or the pool (design §9.2). */
		canMove?: boolean;
		/** The countries people are in (ISO codes), for the Country filter. */
		countries?: string[];
		// Without the server's list, the countries of the people loaded so far.
	} = $props();

	let picked = $state<string[]>([]);
	let moving = $state(false);
	const toggle = (id: string, on: boolean) => (picked = on ? [...picked, id] : picked.filter((x) => x !== id));

	let extra = $state<PersonItem[]>([]);
	let cursor = $state<string | null>(null);
	let more = $state(false);
	let loading = $state(false);
	let failed = $state(false);
	let text = $state('');
	let timer: ReturnType<typeof setTimeout> | undefined;

	// A new first page (a filter changed, a live refresh) starts the list again.
	$effect(() => {
		void page;
		picked = [];
		extra = [];
		cursor = page.next_cursor;
		more = page.next_cursor !== null;
		failed = false;
	});
	$effect(() => {
		text = filters.q;
	});

	const items = $derived([...page.items, ...extra]);
	const inUse = $derived(countries ?? [...new Set(items.flatMap((p) => (p.country ? [p.country] : [])))]);
	const today = istToday();
	const labels = $derived(new Map(statuses.map((s) => [s.code, s.label])));

	function apply(next: Partial<PeopleFilters>) {
		const f = { ...filters, ...next };
		const q = toQuery(f);
		void goto(q ? `?${q}` : '?', { reset: false, replace: true });
	}

	function typing() {
		clearTimeout(timer);
		timer = setTimeout(() => apply({ q: text.trim() }), 250);
	}

	async function showMore() {
		if (loading || !cursor) return;
		loading = true;
		failed = false;
		try {
			const res = await api(fetch, `/api/sales/people?${toApiQuery(filters, cursor)}`);
			if (!res.ok) throw new Error(String(res.status));
			const next = (await res.json()) as PersonPage;
			extra = [...extra, ...next.items];
			cursor = next.next_cursor;
			more = next.next_cursor !== null;
		} catch {
			failed = true;
		} finally {
			loading = false;
		}
	}

	const FOLLOW_UPS = [
		{ value: '', label: 'Any follow-up' },
		{ value: 'late', label: 'Late' },
		{ value: 'today', label: 'Today' },
		{ value: 'future', label: 'Later' },
		{ value: 'none', label: 'None set' }
	];

	const late = (p: PersonItem) => !!p.follow_up_on && p.follow_up_on < today && p.lane === 'working';
	// The Company column: the company, then the job title. The lead's Owner column says who has
	// each person, and who booked the meeting once the lead went to the closer.
	const company = (p: PersonItem) => [p.company_name, p.job_title].filter(Boolean).join(' · ');
	const owner = (p: PersonItem) => [ownerText(p), sdrText(p)].filter(Boolean).join(' · ');
	const columns = $derived({
		lead: canMove,
		name: 'Name',
		detail: 'Company',
		next: 'Next follow-up',
		...(canSeeAll ? { date: 'Owner' } : {}),
		status: 'Status',
		menu: true
	});
	const clearFilters = () => void goto('?', { replace: true });
	const allPicked = $derived(items.length > 0 && items.every((p) => picked.includes(p.id)));
</script>

<div class="bar" role="search">
	<label class="search">
		<span class="sr-only">Search people</span>
		<input
			type="search"
			class="input"
			placeholder="Name, company, email, number"
			maxlength="100"
			bind:value={text}
			oninput={typing}
			data-testid="people-search"
		/>
	</label>
	<div class="filter">
		<Select
			label="Status"
			value={filters.status}
			options={[{ value: '', label: 'Any status' }, ...statuses.filter((s) => !s.hidden || s.code === filters.status).map((s) => ({ value: s.code, label: `${s.short_code ?? s.code} · ${s.label}` }))]}
			onValueChange={(v) => apply({ status: v })}
			testid="filter-status"
		/>
	</div>
	<div class="filter">
		<Select label="Stage" value={filters.lane} options={STAGES} onValueChange={(v) => apply({ lane: v })} testid="filter-lane" />
	</div>
	<div class="filter">
		<Select
			label="Follow-up"
			value={filters.follow_up}
			options={FOLLOW_UPS}
			onValueChange={(v) => apply({ follow_up: v as PeopleFilters['follow_up'] })}
			testid="filter-follow-up"
		/>
	</div>
	<div class="filter">
		<Select label="Country" value={filters.country} options={countryOptions(inUse, filters.country)} onValueChange={(v) => apply({ country: v })} testid="filter-country" />
	</div>
	{#if canSeeAll}
		<label class="check"><input type="checkbox" checked={filters.unassigned} onchange={(e) => apply({ unassigned: e.currentTarget.checked })} /> Unassigned</label>
	{/if}
</div>

{#if canMove && items.length > 0}
	<div class="movebar" role="group" aria-label="With the selected people">
		<label class="check">
			<input type="checkbox" checked={allPicked} onchange={(e) => (picked = e.currentTarget.checked ? items.map((p) => p.id) : [])} data-testid="people-pick-all" />
			Select all shown
		</label>
		<span class="count" id="people-picked">{picked.length === 0 ? 'Select people to move them' : `${picked.length} selected`}</span>
		<button type="button" class="btn quiet" aria-disabled={picked.length === 0 ? 'true' : undefined} aria-describedby={picked.length === 0 ? 'people-picked' : undefined} onclick={() => picked.length && (moving = true)} data-testid="people-move">Move to…</button>
	</div>
	<MoveDialog
		bind:open={moving}
		title={picked.length === 1 ? 'Move 1 person' : `Move ${picked.length} people`}
		personIds={picked}
		onmoved={async () => {
			picked = [];
			await invalidate('app:sales_today');
		}}
	/>
{/if}

<List
	label="People"
	count={items.length}
	{columns}
	filtered={activeCount(filters) > 0 ? { note: filteredNote(filters), onclear: clearFilters } : undefined}
	testid="people-list"
>
	{#snippet empty()}
		{#if activeCount(filters) > 0}
			<EmptyState line="Nobody matches." />
		{:else}
			<EmptyState line="No people yet." />
		{/if}
	{/snippet}
	{#each items as p (p.id)}
		{#snippet pickCell()}
			<input
				type="checkbox"
								aria-label="Select {p.name}"
				checked={picked.includes(p.id)}
				onchange={(e) => toggle(p.id, e.currentTarget.checked)}
				data-testid="person-pick"
			/>
		{/snippet}
		{#snippet ownerCell()}<span class="ui-cell-text">{owner(p)}</span>{/snippet}
		<ListRow
			name={p.name}
			href="/sales/people/{p.id}"
			detail={company(p)}
			next={p.follow_up_on ? rowDay(p.follow_up_on, today) : ''}
			date={canSeeAll ? ownerCell : undefined}
			menu={[
				...(p.main_phone ? [{ label: 'Copy number', onselect: () => void navigator.clipboard?.writeText(p.main_phone ?? '') }] : []),
				...(p.company_id ? [{ label: 'Open company', href: `/sales/companies/${p.company_id}` }] : [])
			]}
			testid="person-row"
			lead={canMove ? pickCell : undefined}
		>
			{#snippet status()}
				{#if late(p)}
					<Status kind="late" text="Late: {labels.get(p.status) ?? p.status}" />
				{:else}
					<Status kind="neutral" text={labels.get(p.status) ?? p.status} />
				{/if}
			{/snippet}
		</ListRow>
	{/each}
</List>

{#if failed}<p class="note">More people could not be loaded. Try again.</p>{/if}
{#if more}
	<div class="more">
		<button type="button" class="btn quiet" aria-disabled={loading} onclick={showMore} data-testid="people-more">Show more</button>
	</div>
{/if}

<style>
	.bar {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
		margin-bottom: var(--space-4);
	}
	/* The search keeps room for its words; the filters wrap under it when the page is narrow. */
	.search {
		flex: 1 1 16rem;
		min-width: 16rem;
	}
	.search input {
		width: 100%;
	}
	.filter {
		flex: 0 1 9.5rem;
		min-width: 0;
	}
	@media (min-width: 900px) {
		.bar > :global(.btn),
		.bar > :global(.check) {
			flex: none;
		}
	}
	@media (max-width: 767px) {
		.filter {
			flex: 1 1 9rem;
		}
	}
	.movebar {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-4);
		align-items: center;
		margin-bottom: var(--space-3);
	}
	.count {
		color: var(--text-2);
	}
	.more {
		display: flex;
		justify-content: center;
		margin-bottom: var(--space-6);
	}
	.note {
		color: var(--text-2);
	}
</style>
