<script lang="ts">
	import { goto } from '$app/navigation';
	import { api } from '$lib/api/client';
	import AuditTable from '$lib/audit/AuditTable.svelte';
	import { searchText } from '$lib/audit/group';
	import { actionLabel } from '$lib/audit/labels';
	import { GROUPS, NO_FILTERS, SOURCES, filtersToParams, isFiltered, toggleGroup } from '$lib/audit/filters';
	import type { AuditFilters, AuditPage, AuditRowView } from '$lib/audit/types';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Select from '$lib/ui/Select.svelte';
	import DatePicker from '$lib/ui/DatePicker.svelte';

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
	const loaded = $derived([...(data.page.rows as AuditRowView[]), ...more]);
	/** The words typed in the search box: it looks in the entries on the page (the line, the person, the project, the note). */
	let q = $state('');
	const rows = $derived(
		q.trim() ? loaded.filter((r) => searchText(actionLabel(r.action, (r.data ?? {}) as Record<string, unknown>), r).includes(q.trim().toLowerCase())) : loaded
	);
	/** User id to name, so a line can say who received the leads or whose calling changed. */
	const names = $derived(new Map((data.people ?? []).map((p) => [p.id, p.name] as [string, string])));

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
	<title>Audit · Settings · Xperienz</title>
</svelte:head>

<PageHeader title="Audit" meta="Changes to people, plans, files, reviews and settings, and decisions recorded for clients. Newest first. Only people with audit rights can open it." />

<form class="bar" aria-label="Filters" onsubmit={(e) => e.preventDefault()}>
	<Field label="Search" width="text">
		{#snippet children(a)}
			<input class="input" type="search" placeholder="Name, project or word" autocomplete="off" bind:value={q} aria-describedby="audit-bar-hint" {...a.input} />
		{/snippet}
	</Field>
	<Field label="Kind of action" width="text">
		{#snippet children(a)}
			<Select
				value={filters.groups.length === 1 ? filters.groups[0] : ''}
				options={[{ value: '', label: filters.groups.length > 1 ? 'Several kinds' : 'Any kind' }, ...GROUPS.map((g) => ({ value: g.key, label: g.label }))]}
				onValueChange={(v) => apply({ ...filters, groups: v ? [v] : [] })}
				{...a.kit}
			/>
		{/snippet}
	</Field>
	{#if data.people}
		<Field label="Person" width="text">
			{#snippet children(a)}
				<Select
					value={filters.actor}
					options={[
						{ value: '', label: 'Everyone' },
						...(data.people ?? []).map((p) => ({ value: p.id, label: `${p.name}${p.side === 'client' ? ' (client)' : ''}${p.deactivated ? ' (deactivated)' : ''}` }))
					]}
					onValueChange={(v) => setField('actor', v)}
					{...a.kit}
				/>
			{/snippet}
		</Field>
	{/if}
	<Field label="Project" width="text">
		{#snippet children(a)}
			<Select
				value={filters.project}
				options={[{ value: '', label: 'All projects' }, ...data.projects.map((p) => ({ value: p.id, label: p.name }))]}
				onValueChange={(v) => setField('project', v)}
				{...a.kit}
			/>
		{/snippet}
	</Field>
	<Field label="From" width="date">
		{#snippet children(a)}
			<DatePicker value={filters.from} label="From" clearable onValueChange={(v) => setField('from', v)} {...a.kit} />
		{/snippet}
	</Field>
	<Field label="To" width="date">
		{#snippet children(a)}
			<DatePicker value={filters.to} label="To" clearable onValueChange={(v) => setField('to', v)} {...a.kit} />
		{/snippet}
	</Field>
	<div class="row-end">
		<button type="button" class="btn quiet" aria-expanded={showMore} aria-controls="audit-more" onclick={() => (moreOpen = !showMore)}>
			{showMore ? 'Fewer filters' : 'More filters'}
		</button>
		{#if isFiltered(filters)}
			<button type="button" class="btn quiet" onclick={() => apply(NO_FILTERS)}>Clear filters</button>
		{/if}
	</div>

	<!-- Under the whole row, so every field in it lines up (3.7). -->
	<p class="bar-hint" id="audit-bar-hint">Search looks in the entries below.</p>

	{#if showMore}
		<div id="audit-more" class="more">
			<label class="toggle">
				<input type="checkbox" checked={filters.recorded} onchange={(e) => setField('recorded', e.currentTarget.checked)} />
				<span>Recorded for the client</span>
			</label>
			<Field label="Source" width="text">
				{#snippet children(a)}
					<Select
						value={filters.source}
						options={[{ value: '', label: 'Any source' }, ...SOURCES.map((s) => ({ value: s.value, label: s.label }))]}
						onValueChange={(v) => setField('source', v)}
						{...a.kit}
					/>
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
		line={q.trim() ? 'Nothing on this page matches those words.' : isFiltered(filters) ? 'Nothing matches these filters.' : 'Nothing has been recorded in this period.'}
		action={q.trim() ? { label: 'Clear the search', onclick: () => (q = '') } : isFiltered(filters) ? { label: 'Clear filters', onclick: () => apply(NO_FILTERS) } : undefined}
	/>
{:else}
	<AuditTable {rows} {names} />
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
	/* The fields share one row with More filters at a laptop's width (3.7). */
	.bar > :global(.fld.text) {
		flex: 1 1 9rem;
		min-width: 9rem;
	}
	.bar-hint {
		flex-basis: 100%;
		margin: calc(-1 * var(--space-2)) 0 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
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
