<script lang="ts">
	import { goto } from '$app/navigation';
	import { api } from '$lib/api/client';
	import AuditTable from '$lib/audit/AuditTable.svelte';
	import { GROUPS, NO_FILTERS, SOURCES, filtersToParams, isFiltered, toggleGroup } from '$lib/audit/filters';
	import type { AuditFilters, AuditPage, AuditRowView } from '$lib/audit/types';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';

	let { data } = $props();

	const filters = $derived(data.filters as AuditFilters);
	/**
	 * Rows loaded by "Load more", on top of the first page, and the page they continue. They
	 * count only while that first page is still the one shown: a filter change loads a new page
	 * and drops them in the same render (QA-1: an `$effect` reset them one render late, so the
	 * old extra rows were joined to the new page and the keyed list held duplicates).
	 */
	let extra = $state.raw<{ of: unknown; rows: AuditRowView[]; next: string | null } | null>(null);
	let loading = $state(false);
	let failedOn = $state.raw<unknown>(null);
	const current = $derived(extra && extra.of === data.page ? extra : null);
	const more = $derived(current?.rows ?? []);
	const cursor = $derived(current ? current.next : (data.page.next ?? null));
	const loadError = $derived(failedOn === data.page ? 'Could not load more entries. Try again.' : '');
	const rows = $derived([...(data.page.rows as AuditRowView[]), ...more]);

	/** The rarer filters stay folded away unless one of them is set (a link from an alert sets them). */
	const moreSet = $derived(!!filters.source || filters.recorded || filters.groups.length > 0);
	let moreOpen = $state(false);
	const showMore = $derived(moreOpen || moreSet);

	function apply(next: AuditFilters) {
		const q = filtersToParams(next).toString();
		void goto(q ? `?${q}` : '?', { replace: true });
	}

	function setField<K extends keyof AuditFilters>(key: K, value: AuditFilters[K]) {
		apply({ ...filters, [key]: value });
	}

	async function loadMore() {
		if (!cursor || loading) return;
		loading = true;
		failedOn = null;
		const of = data.page;
		const before = more;
		const params = filtersToParams(filters);
		params.set('before', cursor);
		try {
			const res = await api(fetch, `/api/admin/audit?${params}`);
			if (!res.ok) throw new Error(String(res.status));
			const page = (await res.json()) as AuditPage;
			// The filters changed while this was loading: the answer belongs to the old list.
			if (of !== data.page) return;
			extra = { of, rows: [...before, ...(page.rows as AuditRowView[])], next: page.next ?? null };
		} catch {
			failedOn = of;
		} finally {
			loading = false;
		}
	}
</script>

<svelte:head>
	<title>Audit · Admin · Xperienz</title>
</svelte:head>

<PageHeader title="Audit" meta="Everything people did in the portal, newest first. Studio people only." />

<form class="bar" aria-label="Filters" onsubmit={(e) => e.preventDefault()}>
	{#if data.people}
		<Field label="Person" width="text">
			{#snippet children(a)}
				<select class="input" value={filters.actor} onchange={(e) => setField('actor', e.currentTarget.value)} {...a.input}>
					<option value="">Everyone</option>
					{#each data.people as p (p.id)}
						<option value={p.id}>{p.name}{p.side === 'client' ? ' (client)' : ''}{p.deactivated ? ' (deactivated)' : ''}</option>
					{/each}
				</select>
			{/snippet}
		</Field>
	{/if}
	<Field label="Project" width="text">
		{#snippet children(a)}
			<select class="input" value={filters.project} onchange={(e) => setField('project', e.currentTarget.value)} {...a.input}>
				<option value="">All projects</option>
				{#each data.projects as p (p.id)}
					<option value={p.id}>{p.name}</option>
				{/each}
			</select>
		{/snippet}
	</Field>
	<Field label="From" width="date">
		{#snippet children(a)}
			<input class="input" type="date" value={filters.from} onchange={(e) => setField('from', e.currentTarget.value)} {...a.input} />
		{/snippet}
	</Field>
	<Field label="To" width="date">
		{#snippet children(a)}
			<input class="input" type="date" value={filters.to} onchange={(e) => setField('to', e.currentTarget.value)} {...a.input} />
		{/snippet}
	</Field>
	<div class="row-end">
		<button type="button" class="btn text" aria-expanded={showMore} aria-controls="audit-more" onclick={() => (moreOpen = !showMore)}>
			{showMore ? 'Fewer filters' : 'More filters'}
		</button>
		{#if isFiltered(filters)}
			<button type="button" class="btn quiet" onclick={() => apply(NO_FILTERS)}>Clear filters</button>
		{/if}
	</div>

	{#if showMore}
		<div id="audit-more" class="more">
			<label class="toggle">
				<input type="checkbox" checked={filters.recorded} onchange={(e) => setField('recorded', e.currentTarget.checked)} />
				<span>Recorded for the client</span>
			</label>
			<Field label="Source" width="text">
				{#snippet children(a)}
					<select class="input" value={filters.source} onchange={(e) => setField('source', e.currentTarget.value)} {...a.input}>
						<option value="">Any source</option>
						{#each SOURCES as s (s.value)}
							<option value={s.value}>{s.label}</option>
						{/each}
					</select>
				{/snippet}
			</Field>
			<div class="chips" role="group" aria-label="Kind of action">
				{#each GROUPS as g (g.key)}
					<button
						type="button"
						class="chip"
						aria-pressed={filters.groups.includes(g.key)}
						onclick={() => apply(toggleGroup(filters, g.key))}>{g.label}</button
					>
				{/each}
			</div>
		</div>
	{/if}
</form>

{#if data.rangeProblem}
	<p class="error-text" data-testid="audit-bad-range" role="alert">
		Choose a start day that is on or before the end day, and a range of at most one year.
	</p>
{:else if rows.length === 0}
	<EmptyState
		testid="audit-empty"
		line={isFiltered(filters) ? 'Nothing matches these filters.' : 'Nothing has been recorded in this period.'}
		action={isFiltered(filters) ? { label: 'Clear filters', onclick: () => apply(NO_FILTERS) } : undefined}
	/>
{:else}
	<AuditTable {rows} />
	<div class="more-rows">
		{#if cursor}
			<button class="btn quiet" type="button" aria-disabled={loading ? 'true' : undefined} onclick={loadMore}>
				{loading ? 'Loading' : 'Load more'}
			</button>
		{:else}
			<p class="muted">That is everything in this period.</p>
		{/if}
		<FormMessage message={loadError} />
	</div>
{/if}

<style>
	.bar {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3) var(--space-4);
		align-items: end;
		margin-bottom: var(--space-5);
	}
	.bar :global(.fld + .fld) {
		margin-top: 0;
	}
	.row-end {
		display: flex;
		gap: var(--space-2);
		align-items: center;
	}
	.more {
		flex-basis: 100%;
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3) var(--space-5);
		align-items: end;
	}
	.toggle {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--hit);
		color: var(--text-strong);
	}
	.chips {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		flex-basis: 100%;
	}
	.chip {
		min-height: var(--hit);
		padding: 0 var(--space-4);
		border: 1px solid var(--control-line);
		border-radius: var(--radius-round);
		background: transparent;
		color: var(--text);
		font: var(--t-label);
		cursor: pointer;
	}
	.chip[aria-pressed='true'] {
		border-color: var(--text-strong);
		color: var(--text-strong);
		background: var(--surface-2);
	}
	.more-rows {
		margin-top: var(--space-4);
	}
</style>
