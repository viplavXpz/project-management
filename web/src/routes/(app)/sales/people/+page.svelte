<script lang="ts">
	// Owner: lane A. The People list (contract C6 lays the route).
	import { goto } from '$app/navigation';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';
	import PeopleList from '$lib/sales/people/PeopleList.svelte';
	import PersonForm from '$lib/sales/people/PersonForm.svelte';
	import { canAssign } from '$lib/sales/people/assign';

	let { data } = $props();
	provideMutator();
	let adding = $state(false);
	const canSeeAll = $derived((data.me.sales_caps ?? []).includes('sales.see_all'));
	const canMove = $derived(canAssign(data.me));
</script>

<svelte:head><title>People · Sales</title></svelte:head>

<PageHeader title="People">
	{#snippet side()}
		<button type="button" class="btn" onclick={() => (adding = true)} data-testid="add-person">Add person</button>
	{/snippet}
</PageHeader>

<PeopleList page={data.page} filters={data.filters} statuses={data.statuses} {canSeeAll} {canMove} countries={data.countries} />

<PersonForm bind:open={adding} onsaved={(id) => goto(`/sales/people/${id}`)} />
