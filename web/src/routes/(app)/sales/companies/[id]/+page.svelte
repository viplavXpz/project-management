<script lang="ts">
	// Owner: lane A. Laid by the foundation (contract C6).
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
</script>

<svelte:head><title>Company · Sales</title></svelte:head>

<PageHeader title="Company" />
<EmptyState line="Coming soon." testid="sales-coming-soon" />
