<script lang="ts">
	// Owner: lane A. The Companies list.
	import { goto } from '$app/navigation';
	import { api } from '$lib/api/client';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import List from '$lib/ui/List.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';
	import type { CompanyItem, CompanyPage } from '$lib/sales/people/types';

	let { data } = $props();
	provideMutator();

	let text = $state('');
	let extra = $state<CompanyItem[]>([]);
	let cursor = $state<string | null>(null);
	let loading = $state(false);
	let timer: ReturnType<typeof setTimeout> | undefined;
	const canSeeAll = $derived((data.me.sales_caps ?? []).includes('sales.see_all'));

	$effect(() => {
		text = data.q;
		extra = [];
		cursor = data.page.next_cursor;
	});
	const items = $derived([...data.page.items, ...extra]);

	function go(q: string, unassigned: boolean) {
		const p = new URLSearchParams();
		if (q) p.set('q', q);
		if (unassigned) p.set('unassigned', 'true');
		const s = p.toString();
		void goto(s ? `?${s}` : '?', { reset: false, replace: true });
	}
	function typing() {
		clearTimeout(timer);
		timer = setTimeout(() => go(text.trim(), data.unassigned), 250);
	}
	async function more() {
		if (!cursor || loading) return;
		loading = true;
		try {
			const p = new URLSearchParams({ limit: '50', cursor });
			if (data.q) p.set('q', data.q);
			if (data.unassigned) p.set('unassigned', 'true');
			const res = await api(fetch, `/api/sales/companies?${p}`);
			if (res.ok) {
				const next = (await res.json()) as CompanyPage;
				extra = [...extra, ...next.items];
				cursor = next.next_cursor;
			}
		} finally {
			loading = false;
		}
	}
	// The owner is sent only to a caller who sees every owner (the server), who has its column.
	const detail = (c: CompanyItem) => [c.segment, c.location].filter(Boolean).join(' · ');
	const filtered = $derived(data.q !== '' || data.unassigned);
	const columns = $derived({
		name: 'Company',
		detail: 'Segment and place',
		...(canSeeAll ? { next: 'Owner' } : {}),
		date: 'People'
	});
	const note = $derived(
		[data.q ? `Searching “${data.q}”` : '', data.unassigned ? 'Unassigned only' : ''].filter(Boolean).join(' · ')
	);
</script>

<svelte:head><title>Companies · Sales</title></svelte:head>

<PageHeader title="Companies" />

<div class="bar" role="search">
	<label class="search">
		<span class="sr-only">Search companies</span>
		<input type="search" class="input" placeholder="Search by company name" maxlength="100" bind:value={text} oninput={typing} data-testid="company-search" />
	</label>
	{#if canSeeAll}
		<label class="check"><input type="checkbox" checked={data.unassigned} onchange={(e) => go(data.q, e.currentTarget.checked)} /> Unassigned</label>
	{/if}
</div>

<List
	label="Companies"
	count={items.length}
	{columns}
	filtered={filtered ? { note, onclear: () => go('', false) } : undefined}
	testid="company-list"
>
	{#snippet empty()}
		<EmptyState line={filtered ? 'No company matches.' : 'No companies yet.'} />
	{/snippet}
	{#each items as c (c.id)}
		{#snippet ownerCell()}<span class="ui-cell-text">{c.owner_name ?? 'Unassigned'}</span>{/snippet}
		<ListRow
			name={c.name}
			href="/sales/companies/{c.id}"
			detail={detail(c)}
			next={canSeeAll ? ownerCell : undefined}
			date={`${c.people_count} ${c.people_count === 1 ? 'person' : 'people'}`}
			testid="company-row"
		/>
	{/each}
</List>
{#if cursor}
	<div class="more"><button type="button" class="btn quiet" aria-disabled={loading} onclick={more}>Show more</button></div>
{/if}

<style>
	.bar {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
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
	.more {
		display: flex;
		justify-content: center;
	}
</style>
