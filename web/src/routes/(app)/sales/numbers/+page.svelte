<script lang="ts">
	// Owner: lane H. The Numbers page (design §9.5): a rep's own dashboard; the sales manager also
	// gets the team's table and can open any rep's dashboard.
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import Select from '$lib/ui/Select.svelte';
	import MyNumbers from '$lib/sales/lead/MyNumbers.svelte';
	import NumbersFilters from '$lib/sales/lead/NumbersFilters.svelte';
	import NumbersTable from '$lib/sales/lead/NumbersTable.svelte';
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
		go({ ...Object.fromEntries(new URLSearchParams(query({ from, to, by }))), market });
	}

	/** This page with the rep's dashboard back on this week, whatever else is chosen. */
	const thisWeek = $derived.by(() => {
		const q = new URLSearchParams(page.url.search);
		for (const k of ['day', 'period', 'pfrom', 'pto']) q.delete(k);
		return `?${q}`;
	});

	function ondays(ask: { day?: string; period?: string; from?: string; to?: string }) {
		if (ask.day) return go({ day: ask.day });
		go({ period: ask.period ?? '', pfrom: ask.from ?? '', pto: ask.to ?? '' });
	}
</script>

<!-- A rep's sidebar says "My numbers": the title says the same (UI audit 23 Dec). -->
<svelte:head><title>{team ? 'Numbers' : 'My numbers'} · Sales</title></svelte:head>

<PageHeader title={team ? 'Numbers' : 'My numbers'} meta={team ? 'Calls, pick-ups and meetings for the days you choose.' : 'Your calls, pick-ups and meetings.'} />

{#if team}
	<div class="who">
		<label for="numbers-rep">Rep report</label>
		<Select id="numbers-rep" bind:value={picked} options={[{ value: 'team', label: 'The whole team' }, ...data.reps]} testid="numbers-rep" onValueChange={(v) => go({ rep_id: v === 'team' ? '' : v, day: '' })} />
	</div>
{/if}

{#if data.rep}
	<MyNumbers numbers={data.rep} period={data.period} {ondays} />
{:else if !team || data.repId}
	<EmptyState line="Choose up to 400 days, with the last day not before the first." testid="numbers-range" />
	<p><a href={thisWeek} data-testid="numbers-this-week">Back to this week</a></p>
{/if}

{#if team}
	<NumbersFilters bind:from bind:to bind:by bind:market repId={data.repId} canCut onchange={apply} />
	{#if data.numbers}
		<NumbersTable numbers={data.numbers} />
	{:else}
		<EmptyState line="Choose up to 400 days, with the last day not before the first." testid="numbers-range" />
	{/if}
{/if}

<style>
	.who {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin-bottom: var(--space-4);
	}
</style>
