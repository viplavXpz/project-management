<script lang="ts">
	// Owner: lane B. Laid by the foundation (contract C6).
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
</script>

<svelte:head><title>Parked · Sales</title></svelte:head>

<PageHeader title="Parked" />
<EmptyState line="Coming soon." testid="sales-coming-soon" />
