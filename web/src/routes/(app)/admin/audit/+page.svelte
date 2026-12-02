<script lang="ts">
	import { goto } from '$app/navigation';
	import { api } from '$lib/api/client';
	import AuditTable from '$lib/audit/AuditTable.svelte';
	import { GROUPS, NO_FILTERS, SOURCES, filtersToParams, isFiltered, toggleGroup } from '$lib/audit/filters';
	import type { AuditFilters, AuditPage, AuditRowView } from '$lib/audit/types';
	import FormMessage from '$lib/ui/FormMessage.svelte';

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
	<title>Audit log · Admin · Xperienz</title>
</svelte:head>

<h1>Audit log</h1>
<p class="muted intro">
	Everything people did in the portal, newest first. Times are in your time zone; the date filter uses IST days. Studio people only: clients never see this page. Use
	<strong>Recorded for the client</strong> to see the decisions the studio recorded on a client's behalf.
</p>

<form class="bar" aria-label="Filters" onsubmit={(e) => e.preventDefault()}>
	<div class="field-group">
		<label for="audit-from">From</label>
		<input id="audit-from" class="input" type="date" value={filters.from} onchange={(e) => setField('from', e.currentTarget.value)} />
	</div>
	<div class="field-group">
		<label for="audit-to">To</label>
		<input id="audit-to" class="input" type="date" value={filters.to} onchange={(e) => setField('to', e.currentTarget.value)} />
	</div>
	{#if data.people}
		<div class="field-group">
			<label for="audit-actor">Person</label>
			<select id="audit-actor" class="input" value={filters.actor} onchange={(e) => setField('actor', e.currentTarget.value)}>
				<option value="">Everyone</option>
				{#each data.people as p (p.id)}
					<option value={p.id}>{p.name}{p.side === 'client' ? ' (client)' : ''}{p.deactivated ? ' (deactivated)' : ''}</option>
				{/each}
			</select>
		</div>
	{/if}
	<div class="field-group">
		<label for="audit-project">Project</label>
		<select id="audit-project" class="input" value={filters.project} onchange={(e) => setField('project', e.currentTarget.value)}>
			<option value="">All projects</option>
			{#each data.projects as p (p.id)}
				<option value={p.id}>{p.code} · {p.name}</option>
			{/each}
		</select>
	</div>
	<div class="field-group">
		<label for="audit-source">Source</label>
		<select id="audit-source" class="input" value={filters.source} onchange={(e) => setField('source', e.currentTarget.value)}>
			<option value="">Any source</option>
			{#each SOURCES as s (s.value)}
				<option value={s.value}>{s.label}</option>
			{/each}
		</select>
	</div>
	<label class="toggle">
		<input type="checkbox" checked={filters.recorded} onchange={(e) => setField('recorded', e.currentTarget.checked)} />
		<span>Recorded for the client</span>
	</label>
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
	{#if isFiltered(filters)}
		<button type="button" class="btn secondary small clear" onclick={() => apply(NO_FILTERS)}>Clear filters</button>
	{/if}
</form>

{#if data.rangeProblem}
	<p class="card" data-testid="audit-bad-range" role="alert">
		Choose a start day that is on or before the end day, and a range of at most one year.
	</p>
{:else if rows.length === 0}
	<p class="card" data-testid="audit-empty">
		{isFiltered(filters) ? 'Nothing matches these filters.' : 'Nothing has been recorded in this period.'}
	</p>
{:else}
	<AuditTable {rows} />
	<div class="more">
		{#if cursor}
			<button class="btn secondary" type="button" aria-disabled={loading ? 'true' : undefined} onclick={loadMore}>
				{loading ? 'Loading…' : 'Load more'}
			</button>
		{:else}
			<p class="muted">That is everything in this period.</p>
		{/if}
		<FormMessage message={loadError} />
	</div>
{/if}

<style>
	.intro {
		max-width: 70ch;
		margin: 0 0 var(--space-5);
	}
	.bar {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3) var(--space-4);
		align-items: end;
		margin-bottom: var(--space-5);
	}
	.field-group {
		display: grid;
		gap: var(--space-1);
		min-width: 0;
	}
	.field-group :global(.input) {
		max-width: 100%;
	}
	.toggle {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 2.75rem;
	}
	.chips {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		flex-basis: 100%;
	}
	.chip {
		padding: var(--space-2) var(--space-3);
		min-height: 2.75rem;
		border: 1px solid var(--border);
		border-radius: 999px;
		background: transparent;
		color: var(--text-2);
		cursor: pointer;
	}
	.chip[aria-pressed='true'] {
		border-color: var(--text-strong);
		color: var(--text-strong);
		background: var(--surface-2);
	}
	.more {
		margin-top: var(--space-4);
	}
</style>
