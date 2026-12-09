<script lang="ts">
	// Owner: lane H. The Numbers page (design §9.5).
	import { goto } from '$app/navigation';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import NumbersFilters from '$lib/sales/lead/NumbersFilters.svelte';
	import NumbersTable from '$lib/sales/lead/NumbersTable.svelte';
	import { query, type By } from '$lib/sales/lead/numbers';
	import { seesTeamNumbers } from '$lib/sales/nav';

	let { data } = $props();

	let from = $state('');
	let to = $state('');
	let by = $state<By>('week');
	$effect(() => {
		from = data.from;
		to = data.to;
		by = data.by;
	});

	// A rep sees their own numbers by week: there is nothing to cut.
	const canCut = $derived(seesTeamNumbers(data.me));

	function apply() {
		void goto(`?${query({ from, to, by, repId: data.repId })}`);
	}
</script>

<svelte:head><title>Numbers · Sales</title></svelte:head>

<PageHeader title="Numbers" meta={canCut ? 'Calls, pick-ups and meetings for the days you choose.' : 'Your calls, pick-ups and meetings.'} />
<NumbersFilters bind:from bind:to bind:by repId={data.repId} {canCut} onchange={apply} />
{#if data.numbers}
	<NumbersTable numbers={data.numbers} />
{:else}
	<EmptyState line="Choose up to 400 days, with the last day not before the first." testid="numbers-range" />
{/if}
