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
	import Status from '$lib/ui/Status.svelte';
	import { EMPTY_FILTERS, activeCount, toApiQuery, toQuery, type PeopleFilters } from './filters';
	import type { PersonItem, PersonPage, StatusDef } from './types';

	let { page, filters, statuses, canSeeAll }: {
		page: PersonPage;
		filters: PeopleFilters;
		statuses: StatusDef[];
		canSeeAll: boolean;
	} = $props();

	let extra = $state<PersonItem[]>([]);
	let cursor = $state<string | null>(null);
	let more = $state(false);
	let loading = $state(false);
	let failed = $state(false);
	let text = $state('');
	let timer: ReturnType<typeof setTimeout> | undefined;

	// A new first page (a filter changed, a live refresh) starts the list again.
	$effect(() => {
		extra = [];
		cursor = page.next_cursor;
		more = page.next_cursor !== null;
		failed = false;
	});
	$effect(() => {
		text = filters.q;
	});

	const items = $derived([...page.items, ...extra]);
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

	const tone = (p: PersonItem) => (p.lane === 'working' ? 'orange' : p.lane === 'meeting' ? 'green' : undefined);
	const late = (p: PersonItem) => !!p.follow_up_on && p.follow_up_on < today && p.lane === 'working';
	const detail = (p: PersonItem) => [p.job_title, p.company_name].filter(Boolean).join(' · ');
</script>

<div class="bar" role="search">
	<label class="search">
		<span class="sr-only">Search people</span>
		<input
			type="search"
			class="input"
			placeholder="Search name, company, email or number"
			maxlength="100"
			bind:value={text}
			oninput={typing}
			data-testid="people-search"
		/>
	</label>
	<label>
		<span class="sr-only">Status</span>
		<select class="input" value={filters.status} onchange={(e) => apply({ status: e.currentTarget.value })} data-testid="filter-status">
			<option value="">Any status</option>
			{#each statuses.filter((s) => !s.hidden || s.code === filters.status) as s (s.code)}<option value={s.code}>{s.code} · {s.label}</option>{/each}
		</select>
	</label>
	<label>
		<span class="sr-only">Lane</span>
		<select class="input" value={filters.lane} onchange={(e) => apply({ lane: e.currentTarget.value })} data-testid="filter-lane">
			<option value="">Any lane</option>
			<option value="working">Working</option>
			<option value="meeting">Meeting</option>
			<option value="closed">Closed</option>
		</select>
	</label>
	<label>
		<span class="sr-only">Follow-up</span>
		<select
			class="input"
			value={filters.follow_up}
			onchange={(e) => apply({ follow_up: e.currentTarget.value as PeopleFilters['follow_up'] })}
			data-testid="filter-follow-up"
		>
			<option value="">Any follow-up</option>
			<option value="late">Late</option>
			<option value="today">Today</option>
			<option value="future">Later</option>
			<option value="none">None set</option>
		</select>
	</label>
	<label>
		<span class="sr-only">Country</span>
		<input
			class="input country"
			placeholder="Country"
			maxlength="2"
			value={filters.country}
			onchange={(e) => apply({ country: e.currentTarget.value.toUpperCase() })}
			data-testid="filter-country"
		/>
	</label>
	{#if canSeeAll}
		<label class="check"><input type="checkbox" checked={filters.unassigned} onchange={(e) => apply({ unassigned: e.currentTarget.checked })} /> Unassigned</label>
	{/if}
	{#if activeCount(filters) > 0}
		<button type="button" class="btn quiet" onclick={() => void goto('?', { replace: true })}>Clear</button>
	{/if}
</div>

<List label="People" count={items.length} hideLabel testid="people-list">
	{#snippet empty()}
		{#if activeCount(filters) > 0}
			<EmptyState line="Nobody matches." action={{ label: 'Clear', onclick: () => void goto('?', { replace: true }) }} />
		{:else}
			<EmptyState line="No people yet." />
		{/if}
	{/snippet}
	{#each items as p (p.id)}
		<ListRow
			name={p.name}
			href="/sales/people/{p.id}"
			tone={tone(p)}
			detail={detail(p)}
			date={p.follow_up_on ? rowDay(p.follow_up_on, today) : ''}
			action={{ label: 'Open', href: `/sales/people/${p.id}` }}
			menu={[
				...(p.main_phone ? [{ label: 'Copy number', onselect: () => void navigator.clipboard?.writeText(p.main_phone ?? '') }] : []),
				...(p.company_id ? [{ label: 'Open company', href: `/sales/companies/${p.company_id}` }] : [])
			]}
			testid="person-row"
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
	.search {
		flex: 1 1 18rem;
		min-width: 0;
	}
	.search input {
		width: 100%;
	}
	.country {
		width: 6rem;
	}
	.check {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
	}
	.more {
		display: flex;
		justify-content: center;
		margin-bottom: var(--space-6);
	}
	.note {
		color: var(--text-2);
	}
	.sr-only {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
		white-space: nowrap;
	}
</style>
