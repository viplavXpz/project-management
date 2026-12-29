<script lang="ts">
	// Owner: lane H. The Numbers page (plan of 29 Dec 2026): the sales manager judges each rep by
	// results, skill, effort and discipline; a rep sees the same figures for themselves only.
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Select from '$lib/ui/Select.svelte';
	import MyNumbers from '$lib/sales/lead/MyNumbers.svelte';
	import NumbersFilters from '$lib/sales/lead/NumbersFilters.svelte';
	import NumbersTable from '$lib/sales/lead/NumbersTable.svelte';
	import ReportFilters from '$lib/sales/lead/ReportFilters.svelte';
	import ReportView from '$lib/sales/lead/ReportView.svelte';
	import { query, type By } from '$lib/sales/lead/numbers';
	import { seesTeamNumbers } from '$lib/sales/nav';

	let { data } = $props();

	let from = $state('');
	let to = $state('');
	let by = $state<By>('week');
	let picked = $state('');
	let market = $state('');
	$effect(() => {
		from = data.from;
		to = data.to;
		by = data.by;
		market = data.market;
		picked = data.repId || 'team';
	});

	const team = $derived(seesTeamNumbers(data.me));
	const csv = $derived((data.me.sales_caps ?? []).includes('sales.numbers'));

	/** The address with these words changed (an empty one is taken out). */
	function go(change: Record<string, string>) {
		const q = new URLSearchParams(page.url.search);
		for (const [k, v] of Object.entries(change)) {
			if (v) q.set(k, v);
			else q.delete(k);
		}
		void goto(`?${q}`, { reset: false });
	}

	function apply() {
		go({ ...Object.fromEntries(new URLSearchParams(query({ from, to, by }))), market, view: 'calls' });
	}

	/** The same days, market and rep in the other view. */
	function viewHref(view: 'reps' | 'calls'): string {
		const q = new URLSearchParams(page.url.search);
		q.delete('by');
		q.delete('day');
		if (view === 'calls') q.set('view', 'calls');
		else q.delete('view');
		return `?${q}`;
	}
</script>

<!-- A rep's sidebar says "My numbers": the title says the same (UI audit 23 Dec). -->
<svelte:head><title>{team ? 'Numbers' : 'My numbers'} · Sales</title></svelte:head>

<PageHeader title={team ? 'Numbers' : 'My numbers'} meta={team ? 'Meetings booked and held, and the work behind them.' : 'Your meetings, calls and follow-ups.'} />

{#snippet who()}
	<Select bind:value={picked} label="Whose numbers" options={[{ value: 'team', label: 'The whole team' }, ...data.reps]} testid="numbers-rep" onValueChange={(v) => go({ rep_id: v === 'team' ? '' : v, day: '' })} />
{/snippet}

{#snippet dashboard()}
	{#if data.rep}
		<MyNumbers numbers={data.rep} period={data.period} covered={!!data.report?.exact?.reps.length} ondays={(ask) => go({ day: ask.day })} />
	{/if}
{/snippet}

{#if team}
	<nav class="views" aria-label="View">
		<a class="btn quiet small choice" href={viewHref('reps')} aria-current={data.view === 'reps' ? 'true' : undefined} data-testid="numbers-view-reps">Reps</a>
		<a class="btn quiet small choice" href={viewHref('calls')} aria-current={data.view === 'calls' ? 'true' : undefined} data-testid="numbers-view-calls">Calls breakdown</a>
	</nav>
{/if}

{#if data.view === 'calls'}
	<NumbersFilters bind:from bind:to bind:by bind:market repId={data.repId} canCut {who} onchange={apply} />
	{#if data.numbers}
		<NumbersTable numbers={data.numbers} />
	{:else}
		<EmptyState line="Choose up to 400 days, with the last day not before the first." testid="numbers-range" />
	{/if}
{:else}
	<ReportFilters
		from={data.from}
		to={data.to}
		market={data.market}
		repId={data.repId}
		markets={team}
		csv={team && csv}
		who={team ? who : undefined}
		onchange={(change) => go({ ...change, day: '' })}
	/>
	{#if data.report}
		<!-- The team's table first; a chosen rep's dashboard under it. A rep's end-of-day report
		     stands right under their own row. -->
		<ReportView report={data.report} {team} between={dashboard} />
	{:else}
		<EmptyState line="Choose up to 400 days, with the last day not before the first." testid="numbers-range" />
		<p><a href="?" data-testid="numbers-this-week">Back to this {team ? 'month' : 'week'}</a></p>
	{/if}
{/if}

<style>
	.views {
		display: flex;
		gap: var(--space-2);
		margin-bottom: var(--space-3);
	}
</style>
