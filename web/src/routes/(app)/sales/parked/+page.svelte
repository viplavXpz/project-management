<script lang="ts">
	// Owner: lane B. Parked leads (design §9.1): the sales lead brings them back or closes them.
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import ParkedList from '$lib/sales/day/ParkedList.svelte';

	let { data } = $props();
</script>

<svelte:head><title>Parked · Sales</title></svelte:head>

<PageHeader title="Parked" meta="Leads whose tries ran out. Nothing is sent to them while they wait here." />

<ParkedList items={data.parked.items} nextCursor={data.parked.next_cursor ?? null} reps={data.reps} paged={data.paged} />
